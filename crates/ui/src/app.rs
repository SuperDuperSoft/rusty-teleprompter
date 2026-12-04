use dioxus::prelude::*;
use gloo_net::http::Request;
use rusty_core::*;
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;
#[wasm_bindgen(module = "/src/interop.js")]
extern "C" {
    fn initialize();
    fn native_boot() -> String;
    fn drain_events() -> String;
    fn native_call(command: &str, payload: &str);
    fn now() -> f64;
    fn local_get(key: &str) -> String;
    fn local_set(key: &str, value: &str);
    fn set_dirty(value: bool);
    fn set_following(value: bool);
    fn uuid() -> String;
    fn request_import();
    fn download_file(name: &str, text: &str);
    fn follow_flow(position: f64, speed: f64, guide: f64, force: bool);
    fn set_remote(prompting: bool, keys_json: &str);
    fn viewport_width() -> f64;
    fn reveal_active_chip();
    fn desktop_voice();
    fn keep_awake(on: bool);
    fn toggle_fullscreen();
    fn camera(command: &str, payload: &str);
    fn local_stamp() -> String;
}
thread_local! {
    /// Session time the pump has measured but not yet ticked. Ticks are
    /// batched so the prompter only re-renders when something it shows
    /// changes; any change to the session first charges this time to the
    /// state that was current while it passed (see Ui::flush_clock).
    static UNTICKED_MS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The PC studio has edits not yet written to the `rusty:draft` recovery
    /// copy. The pump writes it once typing pauses (see Ui::write_draft).
    static DRAFT_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
/// The camera behind the prompter. The platform runs it and reports back
/// with `{"type":"camera"}` events; this only tracks what it said.
#[derive(Clone, Default)]
struct Camera {
    /// The user wants the camera showing.
    on: bool,
    /// The preview is live, so recording can start.
    ready: bool,
    front: bool,
    /// `now()` when recording started.
    recording: Option<f64>,
    /// Whole seconds recorded, as shown.
    seconds: u64,
    /// A record or stop request is waiting for its answer.
    busy: bool,
}
#[derive(Clone)]
struct Ui {
    tablet: bool,
    native: bool,
    library: Library,
    selected: String,
    selected_slide: usize,
    session: Option<Session>,
    pending: Option<Script>,
    removed: bool,
    settings: Settings,
    dirty: bool,
    blocked: bool,
    change: u64,
    last_edit: f64,
    save_status: String,
    message: String,
    addresses: Vec<String>,
    code: String,
    connection: String,
    tablet_status: String,
    voice_ready: bool,
    voice_status: String,
    help: bool,
    pairing: bool,
    settings_open: bool,
    address: String,
    pair_code: String,
    pair_busy: bool,
    follow: bool,
    confirm: Option<String>,
    recovery: Option<Script>,
    preview: bool,
    /// The sync flash shows while `now()` is before this time.
    flash_until: f64,
    /// Remote-key feedback (text, deadline).
    remote_toast: Option<(String, f64)>,
    /// The tablet's script editor is open on `selected`.
    editing: bool,
    /// Scripts edited on the tablet that the PC has not accepted yet.
    unsynced: Vec<String>,
    /// Upload in flight: (script id, `change` when sent, give-up time).
    push_busy: Option<(String, u64, f64)>,
    /// No upload starts before this time (backoff after errors).
    next_push: f64,
    camera: Camera,
}
impl Ui {
    fn new() -> Self {
        initialize();
        let boot: Value = serde_json::from_str(&native_boot()).unwrap_or_default();
        let native = boot["native"].as_bool().unwrap_or(false);
        let settings: Settings = serde_json::from_value(boot["settings"].clone())
            .ok()
            .or_else(|| serde_json::from_str(&local_get("rusty:settings")).ok())
            .unwrap_or_default();
        // Nothing saved yet and a phone-width screen: the tablet-sized default
        // text would fit about four words on a line.
        let first_run = boot["settings"].as_object().is_none_or(|o| o.is_empty())
            && local_get("rusty:settings").is_empty();
        let mut settings = if first_run && native && viewport_width() < 600.0 {
            Settings { font_size: 30.0, ..settings }
        } else {
            settings
        };
        // Stored or host-supplied values may be out of range (or edited by hand).
        settings.clamp();
        let library = serde_json::from_value(boot["library"].clone())
            .unwrap_or_else(|_| Library {
                generation: 0,
                scripts: if native { vec![demo()] } else { vec![] },
            });
        if boot["position"].get("script_id").is_some() {
            local_set("rusty:position", &boot["position"].to_string());
        }
        let selected = library.scripts.first().map(|s| s.id.clone()).unwrap_or_default();
        let recovery = serde_json::from_str(&local_get("rusty:draft")).ok();
        if !native {
            // Reading on this PC: the companion runs the same offline voice model.
            desktop_voice();
        }
        Self {
            tablet: native,
            native,
            library,
            selected,
            selected_slide: 0,
            session: None,
            pending: None,
            removed: false,
            settings,
            dirty: false,
            blocked: false,
            change: 0,
            last_edit: 0.0,
            save_status: "Saved on this PC".into(),
            message: String::new(),
            addresses: vec![],
            code: String::new(),
            connection: boot["connection"]
                .as_str()
                .unwrap_or("Not paired · scripts work offline")
                .into(),
            tablet_status: "Waiting for tablet".into(),
            voice_ready: boot["voiceReady"].as_bool().unwrap_or(false),
            voice_status: boot["voiceStatus"]
                .as_str()
                .unwrap_or("Preparing offline voice model…")
                .into(),
            help: false,
            pairing: false,
            settings_open: false,
            address: ip_only(boot["endpoint"].as_str().unwrap_or("")),
            pair_code: String::new(),
            pair_busy: false,
            follow: true,
            confirm: None,
            recovery,
            preview: false,
            flash_until: 0.0,
            remote_toast: None,
            editing: false,
            unsynced: serde_json::from_str(&local_get("rusty:unsynced")).unwrap_or_default(),
            push_busy: None,
            next_push: 0.0,
            camera: Camera {
                front: local_get("rusty:camera") != "back",
                ..Camera::default()
            },
        }
    }
    fn camera_toggle(&mut self) {
        if self.camera.on {
            self.camera_close();
        } else {
            self.camera.on = true;
            self.camera.ready = false;
            camera("open", &json!({ "front": self.camera.front }).to_string());
        }
    }
    /// Turns the camera off. A recording in progress is stopped and saved.
    fn camera_close(&mut self) {
        if self.camera.on {
            self.camera.on = false;
            self.camera.ready = false;
            camera("close", "{}");
        }
    }
    fn camera_flip(&mut self) {
        if !self.camera.on || self.camera.recording.is_some() || self.camera.busy {
            return;
        }
        self.camera.front = !self.camera.front;
        self.camera.ready = false;
        local_set("rusty:camera", if self.camera.front { "" } else { "back" });
        camera("open", &json!({ "front": self.camera.front }).to_string());
    }
    fn camera_record(&mut self) {
        if !self.camera.ready || self.camera.busy {
            return;
        }
        self.camera.busy = true;
        if self.camera.recording.is_some() {
            camera("stop", "{}");
        } else {
            let title = self.session.as_ref().map(|s| s.script.title.clone()).unwrap_or_default();
            let name = recording::file_stem(&title, &local_stamp());
            camera("record", &json!({ "name": name }).to_string());
        }
    }
    fn camera_event(&mut self, event: &Value) {
        let cam = &mut self.camera;
        match event["state"].as_str().unwrap_or("") {
            "open" => {
                if !cam.on {
                    // Turned off while it was opening.
                    camera("close", "{}");
                    return;
                }
                cam.ready = true;
                cam.busy = false;
                cam.front = event["front"].as_bool().unwrap_or(cam.front);
            }
            // Always the answer to our own "close"; if the camera was turned
            // back on since, the "open" that follows makes it ready again.
            "closed" => {
                cam.ready = false;
                cam.recording = None;
                cam.busy = false;
            }
            "recording" => {
                cam.busy = false;
                if !cam.on {
                    camera("stop", "{}");
                    return;
                }
                cam.recording = Some(now());
                cam.seconds = 0;
                cam.busy = false;
            }
            "saved" => {
                cam.recording = None;
                cam.busy = false;
                let folder = event["folder"].as_str().unwrap_or("");
                self.message = if folder.is_empty() {
                    "Video saved".into()
                } else {
                    format!("Video saved to {folder}")
                };
            }
            "stopped" => {
                cam.recording = None;
                cam.busy = false;
            }
            // Android went to the background; it reopens on its own.
            "paused" => {
                cam.ready = false;
                cam.recording = None;
                cam.busy = false;
            }
            "error" => {
                cam.recording = None;
                cam.busy = false;
                if !cam.ready {
                    // It never opened (permission, no camera, busy): turn it off.
                    cam.on = false;
                }
                self.message = event["message"].as_str().unwrap_or("Camera problem").into();
            }
            _ => {}
        }
    }
    fn script(&self) -> Option<&Script> {
        self.library.scripts.iter().find(|s| s.id == self.selected)
    }
    fn edit(&mut self, f: impl FnOnce(&mut Script)) {
        let id = self.selected.clone();
        if let Some(s) = self.library.scripts.iter_mut().find(|s| s.id == id) {
            f(s);
        }
        self.changed();
    }
    fn changed(&mut self) {
        self.dirty = true;
        // A rejected save is retried once the script is edited again.
        self.blocked = false;
        self.change += 1;
        self.last_edit = now();
        self.save_status = "Saving…".into();
        set_dirty(true);
        if self.native {
            // Marked at once, not when the save runs: a PC library arriving
            // in between must not replace what was just typed.
            if !self.unsynced.contains(&self.selected) {
                self.unsynced.push(self.selected.clone());
            }
        } else {
            // Serialising the whole script on every keystroke is slow for
            // long scripts; the pump writes the draft when typing pauses.
            DRAFT_PENDING.with(|c| c.set(true));
        }
    }
    /// Writes the recovery draft of the selected script, if one is waiting.
    fn write_draft(&self) {
        if DRAFT_PENDING.with(|c| c.replace(false)) {
            if let Some(s) = self.script() {
                local_set("rusty:draft", &serde_json::to_string(s).unwrap());
            }
        }
    }
    /// An emptied title is not saved or uploaded for a few seconds, so the
    /// field is not refilled with the fallback while a new title is typed.
    fn title_pending(&self, id: &str, time: f64) -> bool {
        self.selected == id
            && time - self.last_edit < 5000.0
            && self.script().is_some_and(|s| s.title.trim().is_empty())
    }
    /// The PC studio's save was refused because the script changed elsewhere
    /// (tablet edit or delete): keep this PC's version as a new script. The
    /// original comes back from the companion on the next library refresh.
    fn fork_studio_conflict(&mut self, id: &str) {
        let Some(at) = self.library.scripts.iter().position(|s| s.id == id) else {
            return;
        };
        let mut copy = self.library.scripts.remove(at);
        copy.id = uuid();
        copy.revision = 0;
        copy.title = format!("{} (PC copy)", copy.title.chars().take(190).collect::<String>());
        for slide in &mut copy.slides {
            slide.id = uuid();
        }
        if self.selected == id {
            self.selected = copy.id.clone();
        }
        self.library.scripts.push(copy);
        self.message =
            "This script changed somewhere else while you were editing. Your edits here were saved as a copy."
                .into();
        // Saves the copy (and its draft); the refresh after that restores
        // the other version of the original.
        self.changed();
    }
    fn can_switch(&mut self) -> bool {
        if self.dirty {
            self.message = if self.native {
                "Still saving your last change. Try again in a moment."
            } else {
                "Your changes are still saving. Give them a moment, or export a backup."
            }
            .into();
            false
        } else {
            true
        }
    }
    fn new_script(&mut self, sample: bool) {
        if !self.can_switch() {
            return;
        }
        let mut s = if sample {
            demo()
        } else {
            Script {
                id: uuid(),
                title: "Untitled script".into(),
                revision: 0,
                slides: vec![
                    Slide {
                        id: uuid(),
                        title: "Slide 1".into(),
                        text: String::new(),
                    },
                ],
            }
        };
        s.id = uuid();
        s.revision = 0;
        for slide in &mut s.slides {
            slide.id = uuid();
        }
        self.selected = s.id.clone();
        self.selected_slide = 0;
        self.library.scripts.push(s);
        self.changed();
    }
    fn select(&mut self, id: String) {
        if self.selected == id || self.can_switch() {
            self.selected = id;
            self.selected_slide = 0;
        }
    }
    fn duplicate_script(&mut self) {
        if !self.can_switch() {
            return;
        }
        if let Some(mut s) = self.script().cloned() {
            s.id = uuid();
            s.revision = 0;
            s.title = format!("{} copy", s.title.chars().take(190).collect::<String>());
            for slide in &mut s.slides {
                slide.id = uuid();
            }
            self.selected = s.id.clone();
            self.selected_slide = 0;
            self.library.scripts.push(s);
            self.changed();
        }
    }
    fn add_slide(&mut self) {
        let id = uuid();
        self.edit(|s| {
            s.slides
                .push(Slide {
                    id,
                    title: format!("Slide {}", s.slides.len() + 1),
                    text: String::new(),
                })
        });
        self.selected_slide = self
            .script()
            .map(|s| s.slides.len().saturating_sub(1))
            .unwrap_or(0);
    }
    fn duplicate_slide(&mut self) {
        let i = self.selected_slide;
        self.edit(|s| {
            if let Some(mut slide) = s.slides.get(i).cloned() {
                slide.id = uuid();
                slide.title = format!(
                    "{} copy",
                    slide.title.chars().take(190).collect::<String>(),
                );
                s.slides.insert(i + 1, slide);
            }
        });
        self.selected_slide = i + 1;
    }
    fn move_slide(&mut self, delta: isize) {
        let i = self.selected_slide;
        let target = i as isize + delta;
        let n = self.script().map(|s| s.slides.len()).unwrap_or(0);
        if target >= 0 && (target as usize) < n {
            self.edit(|s| s.slides.swap(i, target as usize));
            self.selected_slide = target as usize;
        }
    }
    fn open(&mut self, id: String) {
        if let Some(s) = self.library.scripts.iter().find(|s| s.id == id).cloned() {
            let mut session = Session::new(s);
            configure_session(&mut session, &self.settings);
            if let Ok(saved) = serde_json::from_str(&local_get("rusty:position")) {
                session.restore(&saved);
            }
            self.session = Some(session);
            self.pending = None;
            self.removed = false;
            self.follow = true;
        }
    }
    fn apply_pending(&mut self) {
        if let (Some(session), Some(pending)) = (&mut self.session, &self.pending) {
            if !session.phase.running() {
                session.apply_revision(pending.clone());
                self.pending = None;
                self.follow = true;
            }
        }
    }
    fn receive_library(&mut self, mut library: Library) {
        // Tablet edits the PC has not accepted yet win over the PC's copy
        // until they upload (a conflict then keeps them as a copy).
        let kept = self.native && !self.unsynced.is_empty();
        if kept {
            for id in &self.unsynced {
                if let Some(local) = self.library.scripts.iter().find(|s| &s.id == id) {
                    match library.scripts.iter_mut().find(|s| &s.id == id) {
                        Some(remote) => *remote = local.clone(),
                        None => library.scripts.push(local.clone()),
                    }
                }
            }
        }
        if let Some(s) = &self.session {
            let newest = library.scripts.iter().find(|v| v.id == s.script.id);
            self.removed = newest.is_none();
            self.pending = newest.filter(|v| v.revision != s.script.revision).cloned();
        }
        self.library = library;
        if kept {
            self.store_library();
        }
        if self.editing && self.script().is_none() {
            self.editing = false;
        }
        self.apply_pending();
    }
    /// The tablet has been paired with a PC (it may be offline right now).
    fn paired(&self) -> bool {
        !self.connection.starts_with("Not paired")
    }
    fn save_unsynced(&self) {
        local_set("rusty:unsynced", &serde_json::to_string(&self.unsynced).unwrap());
    }
    /// Writes the tablet's library to its offline cache.
    fn store_library(&self) {
        native_call(
            "save_library",
            &json!({ "generation" : self.library.generation, "scripts" : self.library.scripts })
                .to_string(),
        );
    }
    /// The PC changed a script the tablet also edited: keep the tablet's
    /// version as a new script and take the PC's version of the original.
    fn fork_conflict(&mut self, id: &str) {
        let Some(mut copy) = self.library.scripts.iter().find(|s| s.id == id).cloned() else {
            return;
        };
        copy.id = uuid();
        copy.revision = 0;
        copy.title = format!("{} (tablet copy)", copy.title.chars().take(180).collect::<String>());
        for slide in &mut copy.slides {
            slide.id = uuid();
        }
        self.unsynced.retain(|x| x != id);
        self.unsynced.push(copy.id.clone());
        if self.selected == id {
            self.selected = copy.id.clone();
        }
        self.library.scripts.push(copy);
        self.message =
            "This script also changed on the PC. Your tablet edits were saved as a copy.".into();
        self.save_unsynced();
        self.store_library();
        native_call("refresh", "");
    }
    /// Deletes the selected script from the tablet, and from the PC when it syncs there.
    fn delete_tablet_script(&mut self) {
        self.confirm = None;
        let Some(script) = self.script().cloned() else { return };
        if self.push_busy.as_ref().is_some_and(|p| p.0 == script.id) {
            self.message = "This script is syncing. Try again in a moment.".into();
        } else if !self.paired() || script.revision == 0 {
            self.remove_local(&script.id);
        } else if self.connection.starts_with("Connected") {
            native_call(
                "delete",
                &json!({ "id" : script.id, "revision" : script.revision }).to_string(),
            );
        } else {
            self.message = "Connect to the PC to delete a script that syncs with it.".into();
        }
    }
    fn remove_local(&mut self, id: &str) {
        self.library.scripts.retain(|s| s.id != id);
        self.unsynced.retain(|x| x != id);
        if self.selected == id {
            self.selected = self.library.scripts.first().map(|s| s.id.clone()).unwrap_or_default();
            self.selected_slide = 0;
            self.editing = false;
        }
        self.save_unsynced();
        self.store_library();
    }
    fn voice_blocked(&self, action: &str) -> bool {
        matches!(action, "toggle" | "forward" | "play")
            && self.session.as_ref().is_some_and(|s| !s.phase.running()) && self.native
            && !self.voice_ready
    }
    /// Ticks the session by the batched pump time, so time that passed before
    /// a change is charged to the state it passed in, not the new one.
    fn flush_clock(&mut self) {
        let ms = UNTICKED_MS.with(|c| c.replace(0));
        if let Some(session) = &mut self.session {
            session.tick(ms);
        }
    }
    fn action(&mut self, action: &str) {
        self.flush_clock();
        if self.voice_blocked(action) {
            self.message = self.voice_status.clone();
            return;
        }
        if let Some(s) = &mut self.session {
            match action {
                "toggle" => {
                    if s.phase.running() {
                        s.pause();
                    } else if s.phase == Phase::Finished {
                        s.read_again();
                    } else {
                        s.start();
                    }
                }
                "forward" => s.forward(),
                "play" => {
                    if !s.phase.running() {
                        s.start();
                    }
                }
                "skip_roll" => s.skip_roll(),
                "dismiss_lost" => s.dismiss_lost(),
                // Nothing is running before Start, so there is nothing to pause.
                "pause" if s.phase == Phase::Ready => {}
                "pause" => s.pause(),
                "next" => s.next(),
                "previous" => s.previous(),
                "restart" => s.restart(),
                "retake" => s.retake(),
                "back_sentence" => s.back_sentence(),
                _ => {}
            }
        }
        self.apply_pending();
        self.follow = true;
    }
    /// Dispatches a remote key action (§9) and shows what it did.
    fn remote_action(&mut self, action: RemoteAction) {
        let name = match action {
            RemoteAction::Forward => "forward",
            RemoteAction::Toggle => "toggle",
            RemoteAction::Play => "play",
            RemoteAction::Pause => "pause",
            RemoteAction::BackSentence => "back_sentence",
            RemoteAction::Retake => "retake",
        };
        let blocked = self.voice_blocked(name);
        let Some(before) = self.session.as_ref().map(|s| (s.phase, s.slide_index)) else {
            return;
        };
        self.action(name);
        let Some(s) = &self.session else { return };
        if blocked {
            return;
        }
        let after = (s.phase, s.slide_index);
        if let Some(text) = crate::remote_toast::remote_toast_text(action, before, after, s.take) {
            self.remote_toast = Some((text, now() + 1500.0));
        }
    }
    /// The prompter is shown and no sheet or modal is open.
    fn prompting(&self) -> bool {
        self.tablet && self.session.is_some() && !self.help && !self.pairing
            && !self.settings_open && self.confirm.is_none() && self.recovery.is_none()
    }
    fn save_settings(&mut self) {
        self.settings.clamp();
        let text = serde_json::to_string(&self.settings).unwrap();
        local_set("rusty:settings", &text);
        native_call("settings", &text);
        if let Some(session) = &mut self.session {
            configure_session(session, &self.settings);
            let (position, _) = session.flow_after(0).unwrap_or((0.0, 0.0));
            follow_flow(position, 0.0, self.settings.guide, true);
        }
    }
    fn export(&self, plain: bool) {
        if let Some(s) = self.script() {
            let name: String = s
                .title
                .chars()
                .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
                .take(80)
                .collect();
            let name = if name.is_empty() { "script".into() } else { name };
            if plain {
                let text = format!(
                    "{}\n\n{}",
                    s.title,
                    s
                        .slides
                        .iter()
                        .enumerate()
                        .map(|(i, sl)| {
                            format!(
                                "=== Slide {}: {} ===\n\n{}",
                                i + 1,
                                sl.title,
                                sl.text,
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                );
                download_file(&format!("{name}.txt"), &text);
            } else {
                download_file(
                    &format!("{name}.rustyprompter.json"),
                    &serde_json::to_string_pretty(s).unwrap(),
                );
            }
        }
    }
    fn import(&mut self, name: &str, text: &str) {
        if name.ends_with(".json") {
            if !self.can_switch() {
                return;
            }
            match serde_json::from_str::<Script>(text) {
                Ok(mut s) => {
                    // The same limits the companion enforces when saving.
                    if s.slides.len() > 500
                        || s.slides.iter().any(|sl| sl.text.chars().count() > 100_000)
                        || s.slides.iter().map(|sl| sl.text.len()).sum::<usize>() > 1_000_000
                    {
                        self.message =
                            "That backup is too large. Use at most 500 slides and 100,000 characters per slide."
                                .into();
                        return;
                    }
                    s.id = uuid();
                    s.revision = 0;
                    s.title = if s.title.trim().is_empty() {
                        "Untitled script".into()
                    } else {
                        s.title.chars().take(200).collect()
                    };
                    for slide in &mut s.slides {
                        slide.id = uuid();
                        if slide.title.chars().count() > 200 {
                            slide.title = slide.title.chars().take(200).collect();
                        }
                    }
                    self.selected = s.id.clone();
                    self.selected_slide = 0;
                    self.library.scripts.push(s);
                    self.changed();
                }
                Err(_) => {
                    self.message = "That file is not a RustyPrompter script backup."
                        .into();
                }
            }
        } else {
            if self.script().is_none() {
                self.new_script(false);
            }
            let title = name
                .trim_end_matches(".txt")
                .chars()
                .take(200)
                .collect::<String>();
            let slide = Slide {
                id: uuid(),
                title,
                text: text.into(),
            };
            if text.chars().count() > 100_000 {
                self.message = "Use at most 100,000 characters per slide.".into();
                return;
            }
            self.edit(|s| {
                if s.slides.len() == 1 && s.slides[0].text.is_empty() {
                    s.slides[0] = slide;
                } else {
                    s.slides.push(slide);
                }
            });
            self.selected_slide = self.script().unwrap().slides.len() - 1;
        }
    }
}
/// Applies hold/countdown settings. An idle countdown (not yet ticking) is
/// reset to the new length; a started countdown keeps its remaining time.
fn configure_session(session: &mut Session, settings: &Settings) {
    let idle = session.remaining_ms >= session.countdown_ms;
    session.configure(settings);
    if idle {
        session.remaining_ms = session.countdown_ms;
    }
}
/// Describes what reaching the end of a slide does, e.g. "starts a 5-second countdown".
fn end_of_slide_text(settings: &Settings) -> String {
    if settings.hold_at_end {
        "holds until you tap Next".into()
    } else {
        format!("starts a {:.0}-second countdown", settings.countdown_secs)
    }
}
/// "1 slide", "2 slides".
fn count_of(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}
/// Keep only characters that can appear in an IPv4 address with optional port.
/// A pasted "http://192.168.1.5:8766/" becomes "192.168.1.5" (default port dropped).
fn ip_only(raw: &str) -> String {
    let trimmed = raw.trim();
    let without_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    let host = without_scheme.split('/').next().unwrap_or("");
    let host = host.strip_suffix(":8766").unwrap_or(host);
    host.chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ':')
        .take(21)
        .collect()
}
#[allow(non_snake_case)]
pub fn App() -> Element {
    let state = use_signal(Ui::new);
    use_future(move || pump(state));
    let tablet = state.read().tablet;
    rsx! {
        document::Link { rel: "stylesheet", href: "/assets/main.css" }
        if tablet {
            TabletApp { state }
        } else {
            Studio { state }
        }
        Overlays { state }
    }
}
async fn fetch_json(
    path: &str,
    method: &str,
    body: Option<&Script>,
) -> Result<Value, String> {
    let request = match method {
        "PUT" => Request::put(path).json(body.unwrap()).map_err(|e| e.to_string())?,
        "DELETE" => Request::delete(path).build().map_err(|e| e.to_string())?,
        "POST" => Request::post(path).build().map_err(|e| e.to_string())?,
        _ => Request::get(path).build().map_err(|e| e.to_string())?,
    };
    let response = request
        .send()
        .await
        .map_err(|_| {
            "The PC companion is unavailable. Keep its window open.".to_string()
        })?;
    let ok = response.ok();
    let value: Value = response
        .json()
        .await
        .map_err(|_| "The companion returned an unreadable response.".to_string())?;
    if ok {
        Ok(value)
    } else {
        Err(value["detail"].as_str().unwrap_or("Could not save this script.").into())
    }
}
/// Applies one event drained from `window.__rustyEvents`.
fn handle_event(ui: &mut Ui, event: &Value) {
    match event["type"].as_str().unwrap_or("") {
        "library" => {
            if let Ok(lib) = serde_json::from_value(event.clone()) {
                ui.receive_library(lib);
            }
        }
        "speech" => {
            let text = event["text"].as_str().unwrap_or("");
            let is_final = event["final"].as_bool().unwrap_or(false);
            if let Some(session) = &mut ui.session {
                session.speech_for_take(text, is_final, event["take"].as_u64());
            }
            ui.apply_pending();
        }
        "voice" => {
            ui.voice_ready = event["ready"].as_bool().unwrap_or(false);
            ui.voice_status = event["message"].as_str().unwrap_or("").into();
        }
        "connection" => {
            ui.connection = event["message"].as_str().unwrap_or("").into();
        }
        "paired" => {
            ui.pair_busy = false;
            ui.pairing = false;
            ui.message.clear();
        }
        "pair_error" => {
            ui.pair_busy = false;
            ui.message = event["message"]
                .as_str()
                .unwrap_or("Could not connect.")
                .into();
        }
        "permission_granted" => {
            if let Some(s) = &mut ui.session {
                s.start();
            }
        }
        "audio_error" => {
            ui.action("pause");
            ui.message = event["message"]
                .as_str()
                .unwrap_or("Microphone unavailable")
                .into();
        }
        "push_ok" => {
            let id = event["id"].as_str().unwrap_or("");
            // An answer for some other upload leaves the one in flight alone.
            let sent = if ui.push_busy.as_ref().is_some_and(|p| p.0 == id) {
                ui.push_busy.take().map(|p| p.1)
            } else {
                None
            };
            if let Some(s) = ui.library.scripts.iter_mut().find(|s| s.id == id) {
                s.revision = event["revision"].as_u64().unwrap_or(s.revision);
            }
            // Edits made while uploading go up next time, at the new revision.
            if sent == Some(ui.change) && !ui.dirty {
                ui.unsynced.retain(|x| x != id);
            }
            ui.save_unsynced();
            ui.store_library();
        }
        "push_error" => {
            let id = event["id"].as_str().unwrap_or("").to_string();
            ui.push_busy = None;
            ui.next_push = now() + 8000.0;
            if event["status"].as_u64() == Some(409) {
                ui.fork_conflict(&id);
            } else {
                ui.message = event["message"].as_str().unwrap_or("Could not sync with the PC.").into();
                // Retried last, so a script the PC keeps refusing does not
                // hold up the others waiting behind it.
                if let Some(at) = ui.unsynced.iter().position(|x| x == &id) {
                    let failed = ui.unsynced.remove(at);
                    ui.unsynced.push(failed);
                    ui.save_unsynced();
                }
            }
        }
        "delete_ok" => {
            let id = event["id"].as_str().unwrap_or("").to_string();
            ui.remove_local(&id);
        }
        "pause" => {
            // The page was hidden and may be closed next: save the draft now.
            ui.write_draft();
            ui.action("pause");
        }
        "camera" => ui.camera_event(event),
        "error" | "grammar_error" =>ui.message = event["message"].as_str().unwrap_or("").into(),
        "import" => {
            ui.import(
                event["name"].as_str().unwrap_or("script.txt"),
                event["text"].as_str().unwrap_or(""),
            )
        }
        _ => {}
    }
}
/// Ticks the session by the batched clock and clears an expired flash.
fn tick_clock(ui: &mut Ui) {
    ui.flush_clock();
    if ui.flash_until > 0.0 && now() >= ui.flash_until {
        ui.flash_until = 0.0;
    }
    if ui.remote_toast.as_ref().is_some_and(|t| now() >= t.1) {
        ui.remote_toast = None;
    }
    ui.apply_pending();
}
async fn pump(mut state: Signal<Ui>) {
    native_call("ui_ready", "");
    let mut previous = now();
    let mut last_poll = -3000.0;
    let mut last_persist = -2000.0;
    let mut audio = false;
    let mut current_take: Option<(String, u64, u64)> = None;
    // The reading position last sent to the scroller (None: jump, not glide).
    let mut shown_word: Option<(f64, f64)> = None;
    let mut was_following = true;
    // (script id, sync_mark) last seen; a change within one script means a
    // pre-roll just ended.
    let mut seen_mark: Option<(String, u64)> = None;
    let mut remote = Remote::new(false);
    // (prompting, volume_keys) last sent to JS and native.
    let mut remote_key: Option<(bool, bool)> = None;
    // Grammar last sent (None inside = full vocabulary), and the
    // (script, revision) wanted when it was last worked out.
    let mut grammar_key: Option<Option<(String, u64)>> = None;
    let mut grammar_seen: Option<Option<(String, u64)>> = None;
    let mut voice_was_ready = false;
    // Position last written to storage and sent to the tablet shell.
    let mut last_position = String::new();
    loop {
        gloo_timers::future::TimeoutFuture::new(50).await;
        let time = now();
        let elapsed = (time - previous).max(0.0) as u64;
        previous = time;
        // A long gap (backgrounded tab, stalled timer) counts as one short step.
        let clock_ms = UNTICKED_MS.with(|c| {
            c.set(c.get() + elapsed.min(250));
            c.get()
        });
        remote.volume_keys = state.peek().settings.volume_keys;
        let events: Vec<Value> = serde_json::from_str(&drain_events())
            .unwrap_or_default();
        // The hold timer is checked after queued key events are applied, so a
        // key-up that waited in the queue past HOLD_MS is still a short press.
        let fired = if events.is_empty() { remote.tick(time) } else { None };
        if events.is_empty() && fired.is_none() {
            let (write, idle) = {
                let ui = state.peek();
                let flash_done = (ui.flash_until > 0.0 && time >= ui.flash_until)
                    || ui.remote_toast.as_ref().is_some_and(|t| time >= t.1);
                match &ui.session {
                    Some(s) => {
                        (flash_done || s.tick_changes_view(clock_ms), !s.phase.mic_open())
                    }
                    None => (flash_done, true),
                }
            };
            if write {
                tick_clock(&mut state.write());
            } else if idle {
                UNTICKED_MS.with(|c| c.set(0));
            }
        } else {
            let mut ui = state.write();
            // Time saved up so far belongs to the state before these events.
            ui.flush_clock();
            for event in events {
                match event["type"].as_str().unwrap_or("") {
                    // Event times are ignored: DOM and native clocks differ.
                    "key" if ui.session.is_some() => {
                        let action = remote.key(
                            event["key"].as_str().unwrap_or(""),
                            event["down"].as_bool().unwrap_or(false),
                            event["repeat"].as_bool().unwrap_or(false),
                            time,
                        );
                        if let Some(action) = action {
                            ui.remote_action(action);
                        }
                    }
                    "key" => {}
                    "key_reset" => remote.reset(),
                    _ => handle_event(&mut ui, &event),
                }
            }
            if let Some(action) = fired.or_else(|| remote.tick(time)) {
                ui.remote_action(action);
            }
            tick_clock(&mut ui);
        }
        let wanted = (state.peek().prompting(), remote.volume_keys);
        if remote_key != Some(wanted) {
            if !wanted.0 {
                remote.reset();
            }
            set_remote(wanted.0, &serde_json::to_string(&remote.keys()).unwrap());
            native_call(
                "remote",
                &json!({ "prompting" : wanted.0, "volume" : wanted.1 }).to_string(),
            );
            remote_key = Some(wanted);
        }
        // The voice engine starts each connection with the full vocabulary
        // and drops commands sent while it is down, so when it comes (back)
        // up the grammar is worked out and sent again.
        let voice_is_ready = state.peek().voice_ready;
        if voice_is_ready && !voice_was_ready {
            grammar_key = None;
            grammar_seen = None;
        }
        voice_was_ready = voice_is_ready;
        // Script vocabulary, sent before the mic logic so a fresh start uses it.
        let candidate = {
            let ui = state.peek();
            ui.session
                .as_ref()
                .filter(|_| ui.settings.script_grammar)
                .map(|s| (s.script.id.clone(), s.script.revision))
        };
        if grammar_seen.as_ref() != Some(&candidate) {
            let (key, payload, too_large) = match &state.peek().session {
                Some(s) if candidate.is_some() => match grammar_json(&s.script) {
                    Some(json) => (candidate.clone(), json, false),
                    None => (None, String::new(), grammar_skip_reason(&s.script) == Some("too_large")),
                },
                _ => (None, String::new(), false),
            };
            if grammar_key.as_ref() != Some(&key) {
                native_call("grammar", &payload);
                grammar_key = Some(key);
            }
            if too_large {
                state.write().message =
                    "Script vocabulary is too large; using the full vocabulary.".into();
            }
            grammar_seen = Some(candidate);
        }
        // Recording timer, and no camera without an open script.
        let recorded = state.peek().camera.recording.map(|t| ((time - t).max(0.0) / 1000.0) as u64);
        if let Some(seconds) = recorded.filter(|s| *s != state.peek().camera.seconds) {
            state.write().camera.seconds = seconds;
        }
        if state.peek().camera.on && state.peek().session.is_none() {
            state.write().camera_close();
        }
        let desired = state.peek().voice_ready
            && state.peek().session.as_ref().is_some_and(|s| s.phase.mic_open());
        if !state.peek().native {
            keep_awake(state.peek().prompting());
        }
        // The voice tag changes with each take and when a pre-roll ends, so
        // the reset sent then also drops speech still in flight from "3-2-1".
        let take_key = state
            .peek()
            .session
            .as_ref()
            .map(|s| (s.script.id.clone(), s.script.revision, s.voice_tag()));
        let take = take_key.as_ref().map_or(0, |k| k.2).to_string();
        if desired != audio {
            if desired {
                native_call("start", &take);
            } else {
                native_call("stop", "");
            }
            audio = desired;
            current_take = take_key;
            shown_word = None;
        } else if take_key != current_take {
            if audio {
                native_call("reset", &take);
            }
            current_take = take_key;
            shown_word = None;
        }
        let mark = state.peek().session.as_ref().map(|s| (s.script.id.clone(), s.sync_mark));
        if mark != seen_mark {
            let roll_ended = matches!((&mark, &seen_mark), (Some((a, _)), Some((b, _))) if a == b);
            // The voice tag changed with the roll's end, so the take_key check
            // above has already sent "reset" (Vosk drops the "3-2-1" audio).
            if roll_ended && state.peek().settings.sync_flash {
                state.write().flash_until = now() + 300.0;
            }
            seen_mark = mark;
        }
        let follow = state.peek().follow;
        if follow && !was_following {
            shown_word = None;
        }
        was_following = follow;
        set_following(follow);
        if let Some(session) = &state.peek().session {
            // The flow is where the reader is now, gliding at their pace
            // ahead of the late microphone. The scroller keeps it on the
            // reading line and animates between these updates.
            let pending = UNTICKED_MS.with(|c| c.get());
            let flow = session.flow_after(pending).unwrap_or((0.0, 0.0));
            if follow && shown_word != Some(flow) {
                follow_flow(flow.0, flow.1, state.peek().settings.guide, shown_word.is_none());
                shown_word = Some(flow);
            }
        }
        if time - last_persist > 1000.0 {
            last_persist = time;
            if let Some(session) = &state.peek().session {
                let saved = serde_json::to_string(&session.position()).unwrap();
                if saved != last_position {
                    local_set("rusty:position", &saved);
                    native_call("position", &saved);
                    last_position = saved;
                }
                native_call(
                    "status",
                    &json!(
                        { "phase" : format!("{:?}", session.phase), "script" : session
                        .script.title, "pending" : state.peek().pending.is_some() }
                    )
                        .to_string(),
                );
            } else if state.peek().native {
                native_call(
                    "status",
                    &json!({ "phase" : "Library", "script" : "", "pending" : false })
                        .to_string(),
                );
            }
        }
        if state.peek().native {
            // Tablet edits: save to the offline cache, then upload to the PC.
            let save = {
                let ui = state.peek();
                ui.dirty && time - ui.last_edit >= 400.0
            };
            if save {
                let mut ui = state.write();
                ui.dirty = false;
                set_dirty(false);
                ui.save_unsynced();
                ui.store_library();
            }
            let push = {
                let ui = state.peek();
                let idle = ui.push_busy.as_ref().is_none_or(|p| time >= p.2);
                (ui.connection.starts_with("Connected") && idle && !ui.dirty && time >= ui.next_push)
                    .then(|| ui.unsynced.first().cloned())
                    .flatten()
                    .filter(|id| !ui.title_pending(id, time))
            };
            if let Some(id) = push {
                let mut ui = state.write();
                match ui.library.scripts.iter().find(|s| s.id == id).cloned() {
                    Some(mut script) => {
                        // The PC refuses an empty title.
                        if script.title.trim().is_empty() {
                            script.title = "Untitled script".into();
                        }
                        ui.push_busy = Some((id, ui.change, time + 15000.0));
                        ui.next_push = time + 500.0;
                        native_call("push", &serde_json::to_string(&script).unwrap());
                    }
                    None => {
                        ui.unsynced.retain(|x| x != &id);
                        ui.save_unsynced();
                    }
                }
            }
        }
        if !state.peek().native && time - state.peek().last_edit >= 300.0 {
            state.peek().write_draft();
        }
        if !state.peek().native && !state.peek().tablet {
            let save = {
                let ui = state.peek();
                if ui.dirty
                    && !ui.blocked
                    && time - ui.last_edit >= 500.0
                    && !ui.title_pending(&ui.selected, time)
                {
                    ui.script().cloned().map(|mut s| {
                        // The companion refuses an empty title.
                        if s.title.trim().is_empty() {
                            s.title = "Untitled script".into();
                        }
                        (s, ui.change)
                    })
                } else {
                    None
                }
            };
            if let Some((script, change)) = save {
                match fetch_json(
                        &format!("/api/scripts/{}", script.id),
                        "PUT",
                        Some(&script),
                    )
                    .await
                {
                    Ok(value) => {
                        let mut ui = state.write();
                        if let Some(current) = ui
                            .library
                            .scripts
                            .iter_mut()
                            .find(|s| s.id == script.id)
                        {
                            current.revision = value["revision"]
                                .as_u64()
                                .unwrap_or(current.revision);
                        }
                        if ui.change == change {
                            ui.dirty = false;
                            ui.save_status = "All changes saved".into();
                            ui.message.clear();
                            DRAFT_PENDING.with(|c| c.set(false));
                            local_set("rusty:draft", "");
                            set_dirty(false);
                        } else {
                            // Edited while saving: the draft must carry the
                            // revision this save produced, or restoring it
                            // would look like a conflict with our own save.
                            DRAFT_PENDING.with(|c| c.set(true));
                            ui.write_draft();
                        }
                    }
                    Err(error) if error.contains("newer version") => {
                        state.write().fork_studio_conflict(&script.id);
                    }
                    Err(error) => {
                        let mut ui = state.write();
                        // Retried when the script is next edited (see changed()).
                        ui.blocked = error.contains("unique slide");
                        ui.save_status = "Unsaved changes".into();
                        ui.message = error;
                        ui.last_edit = time + 1000.0;
                    }
                }
            }
            if time - last_poll >= 2000.0 {
                last_poll = time;
                // Naming the generation we hold lets the companion leave the
                // scripts out of the reply when nothing changed.
                let known = state.peek().library.generation;
                let url = format!("/api/state?generation={known}");
                match fetch_json(&url, "GET", None).await {
                    Ok(value) => {
                        let addresses: Vec<String> = value["addresses"]
                            .as_array()
                            .map(|v| {
                                v.iter()
                                    .filter_map(|s| s.as_str().map(String::from))
                                    .collect()
                            })
                            .unwrap_or_default();
                        let code = value["pairingCode"].as_str().unwrap_or("").to_string();
                        let tablet_status = if let Some(t) = value["tablets"]
                            .as_array()
                            .and_then(|v| v.first())
                        {
                            format!(
                                "Tablet connected · {}{}",
                                t["phase"].as_str().unwrap_or("Ready"),
                                if t["pending"].as_bool().unwrap_or(false) {
                                    " · Update waiting"
                                } else {
                                    ""
                                },
                            )
                        } else {
                            "Waiting for tablet".to_string()
                        };
                        // Most polls change nothing; writing the state then
                        // would re-render the whole studio every two seconds.
                        let (same, fresh) = {
                            let ui = state.peek();
                            (
                                ui.addresses == addresses
                                    && ui.code == code
                                    && ui.tablet_status == tablet_status,
                                !ui.dirty
                                    && !ui.blocked
                                    && value.get("scripts").is_some()
                                    && value["generation"].as_u64() != Some(ui.library.generation),
                            )
                        };
                        if same && !fresh {
                            continue;
                        }
                        let mut ui = state.write();
                        ui.addresses = addresses;
                        ui.code = code;
                        ui.tablet_status = tablet_status;
                        if fresh {
                            if let Ok(lib) = serde_json::from_value::<Library>(value) {
                                ui.receive_library(lib);
                                if ui.script().is_none() {
                                    ui.selected = ui
                                        .library
                                        .scripts
                                        .first()
                                        .map(|s| s.id.clone())
                                        .unwrap_or_default();
                                    ui.selected_slide = 0;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        let mut ui = state.write();
                        ui.tablet_status = "PC companion unavailable".into();
                        ui.message = e;
                    }
                }
            }
        }
    }
}
#[component]
fn Brand() -> Element {
    rsx! {
        div { class: "brand",
            span { class: "brand-icon", "r" }
            span {
                "Rusty"
                b { "Prompter" }
            }
        }
    }
}
#[component]
fn Studio(mut state: Signal<Ui>) -> Element {
    let ui = state.read().clone();
    let (next_badge, next_copy) = if ui.settings.hold_at_end {
        ("‖".to_string(), "Reach the end. The prompter holds until you tap Next.".to_string())
    } else {
        let secs = format!("{:.0}", ui.settings.countdown_secs);
        let copy = format!("Reach the end. A {secs}-second countdown handles the rest.");
        (secs, copy)
    };
    let selected = ui.script().cloned();
    let script = selected
        .clone()
        .unwrap_or(Script {
            id: String::new(),
            title: String::new(),
            revision: 0,
            slides: vec![],
        });
    let sl = script.slides.get(ui.selected_slide).cloned();
    let index = ui.selected_slide;
    let slide = sl
        .clone()
        .unwrap_or(Slide {
            id: String::new(),
            title: String::new(),
            text: String::new(),
        });
    let count = words(&slide.text).len();
    let duration = format_duration(slide_estimate_ms(&slide, ui.settings.speaking_wpm));
    let script_total = format_duration(script_estimate_ms(&script, &ui.settings));
    let end_text = end_of_slide_text(&ui.settings);
    // Home and office Wi-Fi addresses sort first; two are plenty.
    let addresses = ui.addresses.iter().take(2).map(|a| ip_only(a)).collect::<Vec<_>>().join(" or ");
    rsx! {
        div { class: "studio-shell",
            aside { class: "sidebar",
                Brand {}
                div { class: "side-caption", "YOUR SCRIPT STUDIO" }
                button {
                    class: "new-script",
                    onclick: move |_| state.write().new_script(false),
                    span { "+" }
                    " New script"
                }
                div { class: "side-section",
                    "SCRIPTS"
                    span { "{ui.library.scripts.len()}" }
                }
                nav { class: "script-nav", aria_label: "Scripts",
                    {
                        ui.library
                            .scripts
                            .iter()
                            .map(|item| {
                                let id = item.id.clone();
                                let selected = item.id == ui.selected;
                                rsx! {
                                    button {
                                        key: "{item.id}",
                                        class: if selected { "script-item selected" } else { "script-item" },
                                        onclick: move | _ | state
                                                .write().select(id.clone()),
                                        span { class: "script-symbol", "▤" }
                                        div {
                                            strong { "{item.title}" }
                                            small { "{count_of(item.slides.len(), \"slide\")}" }
                                        }
                                    }
                                }
                            })
                    }
                }
                div { class: "sidebar-bottom",
                    div { class: "local-label",
                        span { class: "local-dot" }
                        "ALL YOURS. ALWAYS."
                    }
                    p { "Local scripts. Offline voice following. Zero subscriptions." }
                    div { class: "voice-status",
                        span { class: if ui.voice_ready { "local-dot" } else { "local-dot wait" } }
                        "{ui.voice_status}"
                    }
                    button {
                        class: "sidebar-help",
                        onclick: move |_| state.write().help = true,
                        "Setup & help ↗"
                    }
                }
            }
            main { class: "studio-main",
                header { class: "studio-top",
                    div { class: "breadcrumb",
                        "Script studio"
                        span { "/" }
                        strong {
                            if selected.is_some() {
                                "{script.title}"
                            } else {
                                "Welcome"
                            }
                        }
                    }
                    div { class: "save-state",
                        span { class: if ui.dirty { "save-dot busy" } else { "save-dot" } }
                        "{ui.save_status}"
                    }
                }
                if !ui.message.is_empty() {
                    div { class: "message", role: "alert",
                        span { "{ui.message}" }
                        button {
                            aria_label: "Dismiss message",
                            onclick: move |_| state.write().message.clear(),
                            "×"
                        }
                    }
                }
                section { class: "connection-card",
                    div { class: "connection-icon", "↗" }
                    div { class: "connection-copy",
                        span { class: "eyebrow", "FROM YOUR DESK TO YOUR TABLET" }
                        strong { "{ui.tablet_status}" }
                        small { "Both devices on the same Wi-Fi. Changes sync both ways, automatically." }
                    }
                    div { class: "connection-details",
                        span { class: "address", "{addresses}" }
                        div {
                            span { "PAIRING CODE" }
                            b { "{ui.code}" }
                        }
                    }
                }
                if selected.is_none() {
                    section { class: "welcome",
                        span { class: "welcome-tag", "WELCOME TO RUSTYPROMPTER" }
                        h1 {
                            "A good take starts"
                            br {}
                            "with your words."
                        }
                        p {
                            "Write your script one slide at a time. Read it here or on your tablet:"
                            br {}
                            "the text follows your voice and gives you a breath between slides."
                        }
                        div { class: "welcome-actions",
                            button {
                                class: "primary",
                                onclick: move | _ | state.write()
                                        .new_script(false),
                                "Create a script  +"
                            }
                            button {
                                class: "secondary",
                                onclick: move |_| state.write().new_script(true),
                                "Try the example"
                            }
                        }
                        div { class: "welcome-steps",
                            span { "01  Write on your PC" }
                            span { "02  Read here or on your tablet" }
                            span { "03  Find your flow" }
                        }
                    }
                } else {
                    div { class: "document-header",
                        div {
                            span { class: "eyebrow", "YOUR SCRIPT · ~{script_total} TO READ" }
                            input {
                                class: "script-title",
                                aria_label: "Script title",
                                maxlength: 200,
                                value: "{script.title}",
                                oninput: move |e| {
                                    let value = e.value();
                                    state
                                        .write()
                                        .edit(|s| s.title = value);
                                },
                                // An emptied title gets its fallback on leaving
                                // the field, not while a new one is typed.
                                onblur: move |_| {
                                    if state.peek().script().is_some_and(|s| s.title.trim().is_empty()) {
                                        state.write().edit(|s| s.title = "Untitled script".into());
                                    }
                                },
                            }
                        }
                        div { class: "document-actions",
                            button {
                                class: "secondary",
                                onclick: move | _ |
                                        request_import(),
                                "Import"
                            }
                            button {
                                class: "secondary",
                                onclick: move | _ |
                                        state.read().export(false),
                                "Backup"
                            }
                            button {
                                class: "secondary",
                                onclick: move |_| state.read().export(true),
                                "Export text"
                            }
                            button {
                                class: "secondary",
                                onclick: move |_| state.write().duplicate_script(),
                                "Duplicate"
                            }
                            button {
                                class: "icon-button danger",
                                aria_label: "Delete script",
                                title: "Delete script",
                                onclick: move | _ | state.write().confirm = Some("script"
                                        .into()),
                                "×"
                            }
                            button {
                                class: "preview-button",
                                onclick: move |_| {
                                    let mut u = state.write();
                                    if u.can_switch() {
                                        let id = u.selected.clone();
                                        u.open(id);
                                        u.tablet = true;
                                        u.preview = true;
                                    }
                                },
                                "Read on this PC ↗"
                            }
                        }
                    }
                    div { class: "writing-grid",
                        nav { class: "slides-rail", aria_label: "Script slides",
                            div { class: "rail-heading",
                                span { class: "eyebrow", "SLIDES" }
                                span { class: "count-badge", "{script.slides.len()}" }
                            }
                            {
                                script
                                    .slides
                                    .iter()
                                    .enumerate()
                                    .map(|(i, sl)| {
                                        let title = sl.title.clone();
                                        let word_count = words(&sl.text).len();
                                        let active = i == index;
                                        rsx! {
                                            button {
                                                key: "{sl.id}",
                                                class: if active { "slide-card active" } else { "slide-card" },
                                                onclick: move |_| state.write().selected_slide = i,
                                                span { class: "slide-number", "{i+1:02}" }
                                                div {
                                                    strong { "{title}" }
                                                    small { "{count_of(word_count, \"word\")}" }
                                                }
                                            }
                                        }
                                    })
                            }
                            button {
                                class: "add-slide",
                                onclick: move |
                                        _ | state.write().add_slide(),
                                "+ Add slide"
                            }
                            div { class: "rail-tip",
                                span { "{next_badge}" }
                                p {
                                    "A little breathing room."
                                    small { "The end of a slide {end_text}." }
                                }
                            }                        }
                        article { class: "script-editor",
                            div { class: "editor-bar",
                                span { class: "eyebrow",
                                    if sl.is_some() {
                                        "SLIDE {index+1:02}"
                                    } else {
                                        "ADD A SLIDE TO BEGIN"
                                    }
                                }
                                div {
                                    button {
                                        class: "icon-button",
                                        aria_label: "Move slide up",
                                        disabled: index == 0 || sl.is_none(),
                                        onclick: move |_| state.write().move_slide(-1),
                                        "↑"
                                    }
                                    button {
                                        class: "icon-button",
                                        aria_label: "Move slide down",
                                        disabled: sl.is_none() || index + 1 >= script.slides.len(),
                                        onclick: move | _ | state
                                                .write().move_slide(1),
                                        "↓"
                                    }
                                    button {
                                        class: "text-button",
                                        disabled: sl
                                                .is_none(),
                                        onclick: move |_| state.write().duplicate_slide(),
                                        "Duplicate"
                                    }
                                    button {
                                        class: "text-button danger",
                                        disabled: sl.is_none(),
                                        onclick: move |
                                                _ | state.write().confirm = Some("slide".into()),
                                        "Delete"
                                    }
                                }
                            }
                            input {
                                class: "slide-title",
                                aria_label: "Slide title",
                                maxlength: 200,
                                disabled: sl
                                        .is_none(),
                                value: "{slide.title}",
                                placeholder: "Give this slide a title",
                                oninput: move |e| {
                                    let value = e.value();
                                    state
                                        .write()
                                        .edit(|s| {
                                            if let Some(sl) = s.slides.get_mut(index) {
                                                sl.title = value;
                                            }
                                        });
                                },
                            }
                            textarea {
                                class: "slide-text",
                                aria_label: "Slide script",
                                disabled: sl.is_none(),
                                maxlength: 100000,
                                value: "{slide.text}",
                                placeholder: "Type what you want to say…\n\nA pause, an extra word, a little personality. Read it your way.",
                                oninput: move |e| {
                                    let value = e.value();
                                    state
                                        .write()
                                        .edit(|s| {
                                            if let Some(sl) = s.slides.get_mut(index) {
                                                sl.text = value;
                                            }
                                        });
                                },
                            }
                            footer { class: "editor-footer",
                                span {
                                    strong { "{count}" }
                                    " words"
                                }
                                span { "~{duration}" }
                                span { class: "cue-hint", "[Directions in brackets aren’t read aloud]" }
                            }
                        }
                        aside { class: "tablet-preview",
                            div { class: "rail-heading",
                                span { class: "eyebrow", "THE TABLET VIEW" }
                                span { "Aa" }
                            }
                            div { class: "mini-screen",
                                div { class: "mini-guide" }
                                div { class: "mini-text",
                                    if slide.text.is_empty() {
                                        "Your next great take starts right here."
                                    } else {
                                        "{slide.text}"
                                    }
                                }
                            }
                            div { class: "next-card",
                                span { "{next_badge}" }
                                div {
                                    strong { "Read. Breathe. Next slide." }
                                    p { "{next_copy}" }
                                }
                            }
                            p { class: "preview-note",
                                "Edits made during a take wait until you pause. Your place stays yours."
                            }
                        }
                    }
                }
            }
            input {
                r#type: "file",
                id: "import-file",
                accept: ".txt,.json",
                hidden: true,
            }
        }
    }
}
#[component]
fn TabletApp(mut state: Signal<Ui>) -> Element {
    let ui = state.read().clone();
    if ui.session.is_some() {
        return rsx! {
            Prompter { state }
        };
    }
    if ui.editing && ui.native && ui.script().is_some() {
        return rsx! {
            TabletEditor { state }
        };
    }
    let paired = ui.connection.starts_with("Connected");
    let count = ui.library.scripts.len();
    rsx! {
        main { class: "phone-home",
            header { class: "phone-bar",
                Brand {}
                button {
                    class: "round-button",
                    aria_label: "Help",
                    onclick: move |_| state.write().help = true,
                    "?"
                }
            }
            section { class: "status-panel",
                div { class: "status-row",
                    span { class: if paired { "dot ok" } else { "dot" } }
                    div {
                        strong { "{ui.connection}" }
                    }
                }
                div { class: "status-row",
                    span { class: if ui.voice_ready { "dot ok" } else { "dot wait" } }
                    div {
                        strong { "{ui.voice_status}" }
                    }
                }
                button {
                    class: if paired { "ghost-button wide" } else { "primary wide" },
                    onclick: move |_| {
                        let mut u = state.write();
                        u.message.clear();
                        u.pairing = true;
                    },
                    if paired {
                        "Connect to a different PC"
                    } else {
                        "Connect to PC"
                    }
                }
            }
            if !ui.message.is_empty() {
                div { class: "message", role: "alert",
                    span { "{ui.message}" }
                    button {
                        aria_label: "Dismiss",
                        onclick: move |_| state.write().message.clear(),
                        "×"
                    }
                }
            }
            div { class: "list-heading",
                h1 { "Scripts" }
                span { class: "list-count", "{count}" }
                if ui.native {
                    button {
                        class: "ghost-button small",
                        onclick: move |_| {
                            let mut u = state.write();
                            let before = u.library.scripts.len();
                            u.new_script(false);
                            // Refused while the last edit is still saving.
                            u.editing = u.library.scripts.len() > before;
                        },
                        "+ New"
                    }
                }
            }
            div { class: "script-list",
                {
                    ui.library
                        .scripts
                        .iter()
                        .map(|script| {
                            let id = script.id.clone();
                            let words_total: usize = script
                                .slides
                                .iter()
                                .map(|s| words(&s.text).len())
                                .sum();
                            let slides = script.slides.len();
                            let minutes = script_estimate_ms(script, &ui.settings).div_ceil(60000).max(1);
                            let edit_id = script.id.clone();
                            let unsynced = if ui.paired() && ui.unsynced.contains(&script.id) { " · not synced yet" } else { "" };
                            rsx! {
                                div { class: "script-row-wrap", key: "{script.id}",
                                    button {
                                        class: "script-row",
                                        onclick: move |_| state.write().open(id.clone()),
                                        div {
                                            strong { "{script.title}" }
                                            small { "{count_of(slides, \"slide\")} · {count_of(words_total, \"word\")} · about {minutes} min{unsynced}" }
                                        }
                                        span { class: "chevron", "›" }
                                    }
                                    if ui.native {
                                        button {
                                            class: "round-button edit-button",
                                            aria_label: "Edit {script.title}",
                                            onclick: move |_| {
                                                let mut u = state.write();
                                                u.select(edit_id.clone());
                                                u.editing = u.selected == edit_id;
                                            },
                                            "✎"
                                        }
                                    }
                                }
                            }
                        })
                }
                if count == 0 {
                    div { class: "empty-state",
                        strong { "No scripts yet" }
                        p { "Tap + New to write one here, or write in the PC studio and connect this tablet." }
                    }
                }
            }
        }
    }
}
/// Script and slide editing on the tablet. Edits save to the tablet at once
/// and upload to the PC when connected (see the tablet branch of `pump`).
#[component]
fn TabletEditor(mut state: Signal<Ui>) -> Element {
    // (script, slide index, slide count) the chip strip was last scrolled for.
    let revealed = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<(String, usize, usize)>)));
    let ui = state.read().clone();
    let Some(script) = ui.script().cloned() else {
        return rsx! {};
    };
    let index = ui.selected_slide.min(script.slides.len().saturating_sub(1));
    let slide = script.slides.get(index).cloned();
    let count = slide.as_ref().map(|s| words(&s.text).len()).unwrap_or(0);
    let duration = slide
        .as_ref()
        .map(|s| format_duration(slide_estimate_ms(s, ui.settings.speaking_wpm)))
        .unwrap_or_default();
    let total = script.slides.len();
    let waiting = ui.paired() && ui.unsynced.contains(&script.id);
    let sync = if ui.dirty {
        "Saving…"
    } else if !ui.paired() {
        "Saved on this tablet"
    } else if !waiting {
        "Synced with PC"
    } else if ui.connection.starts_with("Connected") {
        "Syncing to PC…"
    } else {
        "Saved on this tablet · syncs when the PC is online"
    };
    let read_id = script.id.clone();
    // A slide just added, duplicated or moved may sit outside the strip.
    // Only then: this runs on every render, so also on every keystroke.
    let chip = Some((script.id.clone(), index, script.slides.len()));
    if *revealed.borrow() != chip {
        *revealed.borrow_mut() = chip;
        reveal_active_chip();
    }
    rsx! {
        main { class: "phone-home phone-edit",
            header { class: "phone-bar",
                button {
                    class: "round-button",
                    aria_label: "Back to scripts",
                    onclick: move |_| state.write().editing = false,
                    "‹"
                }
                div { class: "edit-heading",
                    strong { "Edit script" }
                    small {
                        span { class: if ui.dirty || waiting { "dot wait" } else { "dot ok" } }
                        "{sync}"
                    }
                }
                button {
                    class: "primary",
                    disabled: total == 0,
                    onclick: move |_| {
                        let mut u = state.write();
                        u.editing = false;
                        u.open(read_id.clone());
                    },
                    "Read ›"
                }
            }
            if !ui.message.is_empty() {
                div { class: "message", role: "alert",
                    span { "{ui.message}" }
                    button {
                        aria_label: "Dismiss",
                        onclick: move |_| state.write().message.clear(),
                        "×"
                    }
                }
            }
            label { class: "field",
                span { "Script title" }
                input {
                    aria_label: "Script title",
                    maxlength: 200,
                    value: "{script.title}",
                    oninput: move |e| {
                        let value = e.value();
                        state
                            .write()
                            .edit(|s| s.title = value);
                    },
                    // An emptied title gets its fallback on leaving the
                    // field, not while a new one is typed.
                    onblur: move |_| {
                        if state.peek().script().is_some_and(|s| s.title.trim().is_empty()) {
                            state.write().edit(|s| s.title = "Untitled script".into());
                        }
                    },
                }
            }
            div { class: "list-heading",
                h1 { "Slides" }
                span { class: "list-count", "{total}" }
                button {
                    class: "ghost-button small",
                    onclick: move |_| state.write().add_slide(),
                    "+ Slide"
                }
            }
            div { class: "slide-chips", aria_label: "Slides",
                {
                    script
                        .slides
                        .iter()
                        .enumerate()
                        .map(|(i, sl)| {
                            let active = i == index;
                            let label = if sl.title.trim().is_empty() {
                                format!("Slide {}", i + 1)
                            } else {
                                sl.title.clone()
                            };
                            rsx! {
                                button {
                                    key: "{sl.id}",
                                    class: if active { "slide-chip active" } else { "slide-chip" },
                                    aria_pressed: "{active}",
                                    onclick: move |_| state.write().selected_slide = i,
                                    b { "{i + 1}" }
                                    span { "{label}" }
                                }
                            }
                        })
                }
            }
            if let Some(slide) = slide {
                section { class: "slide-editor",
                    input {
                        class: "edit-slide-title",
                        aria_label: "Slide title",
                        maxlength: 200,
                        placeholder: "Slide title",
                        value: "{slide.title}",
                        oninput: move |e| {
                            let value = e.value();
                            state
                                .write()
                                .edit(|s| {
                                    if let Some(sl) = s.slides.get_mut(index) {
                                        sl.title = value;
                                    }
                                });
                        },
                    }
                    textarea {
                        class: "edit-slide-text",
                        aria_label: "Slide script",
                        maxlength: 100000,
                        placeholder: "Type what you want to say…",
                        value: "{slide.text}",
                        oninput: move |e| {
                            let value = e.value();
                            state
                                .write()
                                .edit(|s| {
                                    if let Some(sl) = s.slides.get_mut(index) {
                                        sl.text = value;
                                    }
                                });
                        },
                    }
                    p { class: "edit-meta",
                        "{count_of(count, \"word\")} · ~{duration} · [Directions in brackets aren’t read aloud]"
                    }
                    div { class: "edit-actions",
                        button {
                            class: "ghost-button",
                            aria_label: "Move slide up",
                            disabled: index == 0,
                            onclick: move |_| state.write().move_slide(-1),
                            "↑"
                        }
                        button {
                            class: "ghost-button",
                            aria_label: "Move slide down",
                            disabled: index + 1 >= total,
                            onclick: move |_| state.write().move_slide(1),
                            "↓"
                        }
                        button {
                            class: "ghost-button",
                            onclick: move |_| state.write().duplicate_slide(),
                            "Duplicate"
                        }
                        button {
                            class: "ghost-button danger",
                            onclick: move |_| state.write().confirm = Some("slide".into()),
                            "Delete"
                        }
                    }
                }
            } else {
                div { class: "empty-state",
                    strong { "No slides yet" }
                    p { "Tap + Slide above to start writing." }
                }
            }
            button {
                class: "ghost-button wide danger delete-script",
                onclick: move |_| state.write().confirm = Some("script".into()),
                "Delete script"
            }
        }
    }
}
#[component]
fn Prompter(mut state: Signal<Ui>) -> Element {
    let ui = state.read().clone();
    let session = ui.session.as_ref().unwrap();
    let slide = session
        .slide()
        .cloned()
        .unwrap_or(Slide {
            id: String::new(),
            title: String::new(),
            text: String::new(),
        });
    let running = session.phase.running();
    // `current` is the last word the microphone reported; `cursor` is the
    // word being said now, which is what the reader needs to see.
    let current = session.tracker.position;
    let cursor = session.cursor();
    let parts = session.tracker.words.clone();
    // A zero-width number part is invisible; highlight its unit's last part.
    let active = cursor.map(|c| unit_end(&parts, c));
    let roll = if session.phase == Phase::Rolling {
        Some(session.roll_ms.div_ceil(1000))
    } else {
        None
    };
    let take = session.take;
    let raw = slide.text.clone();
    let tail_start = parts.last().map(|w| w.end).unwrap_or(0);
    let tail = raw[tail_start..].to_string();
    let x = if ui.settings.mirror_x { -1 } else { 1 };
    let y = if ui.settings.mirror_y { -1 } else { 1 };
    let transform = format!("transform:scale({x},{y});");
    let text_style = format!(
        "font-size:{}px;line-height:{};padding-left:{}%;padding-right:{}%;padding-top:{}vh;",
        ui.settings.font_size,
        ui.settings.line_spacing,
        ui.settings.margins,
        ui.settings.margins,
        ui.settings.guide * 0.74,
    );
    let countdown = if session.phase == Phase::Countdown {
        Some(session.remaining_ms.div_ceil(1000))
    } else {
        None
    };
    let total = session.script.slides.len();
    let number = session.slide_index + 1;
    let progress = if parts.is_empty() {
        0.0
    } else {
        current.map(|p| (p + 1) as f64 / parts.len() as f64 * 100.0).unwrap_or(0.0)
    };
    // Lost-place hint: the next words, from word indices so cues never show.
    let hint = if ui.settings.lost_hint_popup && session.lost() { session.upcoming(6) } else { None };
    let hint_text = hint
        .clone()
        .map(|r| {
            parts[r]
                .iter()
                .filter(|w| w.start < w.end)
                .map(|w| &raw[w.start..w.end])
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let (dot, dot_label) = if session.hearing() {
        ("dot heard", "Hearing you")
    } else if session.phase.listening() {
        ("dot ok pulse", "Listening")
    } else {
        ("dot", "Not listening")
    };
    let times = if parts.is_empty() {
        String::new()
    } else {
        format!(
            " · {} · ~{} left",
            format_elapsed(session.elapsed_ms),
            format_duration(session.time_left_ms())
        )
    };
    let cam = ui.camera.clone();
    let rec_time = format!("{}:{:02}", cam.seconds / 60, cam.seconds % 60);
    let rec_status = if cam.recording.is_some() { format!("● REC {rec_time} · ") } else { String::new() };
    let status = if ui.preview && !ui.voice_ready {
        "Voice off · use Next to change slides"
    } else if session.phase == Phase::Reading {
        "Listening"
    } else if session.phase == Phase::Rolling {
        "Get ready"
    } else if session.phase == Phase::Countdown {
        "Next slide soon"
    } else if session.phase == Phase::Holding {
        "End of slide"
    } else if session.phase == Phase::Finished {
        "Take complete"
    } else if session.phase == Phase::Paused {
        "Paused"
    } else {
        "Ready"
    };
    rsx! {
        main { class: if cam.on { "prompter camera-on" } else { "prompter" },
            header { class: "prompter-bar",
                button {
                    class: "round-button",
                    aria_label: "Back to scripts",
                    onclick: move |_| {
                        let mut u = state.write();
                        u.action("pause");
                        u.session = None;
                        if u.preview {
                            u.tablet = false;
                            u.preview = false;
                        }
                    },
                    "‹"
                }
                div { class: "prompter-title",
                    strong { "{session.script.title}" }
                    small {
                        span { class: dot, role: "img", aria_label: dot_label }
                        "{rec_status}{status} · Slide {number}/{total}{times}"
                    }
                }
                if cam.on && cam.recording.is_none() {
                    button {
                        class: "round-button",
                        aria_label: "Switch camera",
                        title: if cam.front { "Use the back camera" } else { "Use the front camera" },
                        disabled: !cam.ready || cam.busy,
                        onclick: move |_| state.write().camera_flip(),
                        "⇄"
                    }
                }
                button {
                    class: if cam.on { "round-button camera-button on" } else { "round-button camera-button" },
                    aria_label: if cam.on { "Turn camera off" } else { "Camera" },
                    aria_pressed: "{cam.on}",
                    title: if cam.on { "Turn camera off" } else { "Record yourself with the script on top" },
                    onclick: move |_| state.write().camera_toggle(),
                    "🎥"
                }
                if !ui.native {
                    button {
                        class: "round-button",
                        aria_label: "Full screen",
                        title: "Full screen (F11)",
                        onclick: move |_| toggle_fullscreen(),
                        "⛶"
                    }
                }
                button {
                    class: "round-button",
                    aria_label: "Reading settings",
                    onclick: move |_| {
                        let mut u = state.write();
                        u.action("pause");
                        u.settings_open = true;
                    },
                    "Aa"
                }
            }
            div { class: "progress", div { style: "width:{progress}%" } }
            if ui.pending.is_some() {
                div { class: "notice", "PC edits waiting · they apply when you pause" }
            } else if ui.removed {
                div { class: "notice", "Script removed on PC · this take is kept" }
            }
            if !ui.message.is_empty() {
                div { class: "message dark", role: "alert",
                    span { "{ui.message}" }
                    button {
                        aria_label: "Dismiss",
                        onclick: move |_| state.write().message.clear(),
                        "×"
                    }
                }
            }
            div { class: "prompt-mirror", style: "{transform}",
                if ui.settings.show_guide {
                    div {
                        class: "reading-guide",
                        style: format!(
                            "top:{}%;height:{}px;",
                            ui.settings.guide,
                            ui.settings.font_size * ui.settings.line_spacing,
                        ),
                    }
                }
                div {
                    class: "script-viewport",
                    id: "script-viewport",
                    // Only the first event of a manual scroll: every write
                    // re-renders the whole prompter.
                    onwheel: move |_| {
                        if state.peek().follow {
                            state.write().follow = false;
                        }
                    },
                    ontouchmove: move |_| {
                        if state.peek().follow {
                            state.write().follow = false;
                        }
                    },
                    div { class: "prompt-text", style: "{text_style}",
                        {
                            parts
                                .iter()
                                .enumerate()
                                .map(|(i, word)| {
                                    let previous = if i == 0 { 0 } else { parts[i - 1].end };
                                    let before = raw[previous..word.start].to_string();
                                    let spoken = raw[word.start..word.end].to_string();
                                    let class = match active {
                                        Some(a) if i == a => "spoken-word active-word",
                                        Some(a) if i < a => "spoken-word read-word",
                                        // The next couple of words, so the eye can run ahead.
                                        Some(a) if i <= a + 2 => "spoken-word soon-word",
                                        _ => "spoken-word",
                                    };
                                    let class = if hint.as_ref().is_some_and(|r| r.contains(&i)) {
                                        format!("{class} hint-word")
                                    } else {
                                        class.to_string()
                                    };
                                    let first = unit_start(&parts, i);
                                    rsx! {
                                        span { class: "cue-text", "{before}" }
                                        span {
                                            id: "word-{i}",
                                            class,
                                            onclick: move |_| {
                                                let mut u = state.write();
                                                u.flush_clock();
                                                if let Some(s) = &mut u.session {
                                                    s.seek(first);
                                                }
                                                u.follow = true;
                                            },
                                            "{spoken}"
                                        }
                                    }
                                })
                        }
                        span { class: "cue-text", "{tail}" }
                    }
                }
                if let Some((text, until)) = &ui.remote_toast {
                    if now() < *until {
                        div { class: "remote-toast", role: "status", "{text}" }
                    }
                }
                if hint.is_some() {
                    div { class: "lost-hint", role: "status",
                        span { "Lost your place? Next: “{hint_text}”" }
                        div {
                            button {
                                class: "ghost-button",
                                onclick: move |_| state.write().action("back_sentence"),
                                "Sentence back"
                            }
                            button {
                                class: "ghost-button",
                                onclick: move |_| state.write().action("dismiss_lost"),
                                "Dismiss"
                            }
                        }
                    }
                }
                if !ui.follow && running {
                    button {
                        class: "follow-pill",
                        onclick: move |_| state.write().follow = true,
                        "↓ Follow my voice"
                    }
                }
                if let Some(number) = roll {
                    div { class: "overlay",
                        span { class: "overlay-label", "Starting in" }
                        strong { "{number}" }
                        span { class: "overlay-note", "Take {take}" }
                        button {
                            class: "primary",
                            onclick: move |_| state.write().action("skip_roll"),
                            "Start now"
                        }
                        button {
                            class: "ghost-button",
                            onclick: move |_| state.write().action("pause"),
                            "Cancel"
                        }
                    }
                }
                if let Some(number) = countdown {
                    div { class: "overlay",
                        span { class: "overlay-label", "Next slide in" }
                        strong { "{number}" }
                        button {
                            class: "ghost-button",
                            onclick: move |_| state.write().action("next"),
                            "Go now"
                        }
                    }
                }
                if session.phase == Phase::Finished {
                    div { class: "overlay",
                        span { class: "overlay-label", "That’s a take" }
                        strong { class: "overlay-word", "Done" }
                        button {
                            class: "primary",
                            onclick: move |_| state.write().action("toggle"),
                            "Read again"
                        }
                    }
                }
                if session.phase == Phase::Holding {
                    div { class: "overlay",
                        span { class: "overlay-label", "Slide {number} of {total}" }
                        strong { class: "overlay-word", "End of slide" }
                        button {
                            class: "primary",
                            onclick: move |_| state.write().action("toggle"),
                            "Next slide"
                        }
                        button {
                            class: "ghost-button",
                            onclick: move |_| state.write().action("retake"),
                            "Retake"
                        }
                    }
                }
                if session.phase == Phase::Paused && session.resume_phase() == Phase::Countdown {
                    div { class: "overlay",
                        span { class: "overlay-label", "Countdown paused" }
                        strong { "{session.remaining_ms.div_ceil(1000)}" }
                        span { class: "overlay-note", "Tap Resume when ready" }
                    }
                }
            }
            footer { class: "prompt-controls",
                if cam.on {
                    button {
                        class: if cam.recording.is_some() { "control rec recording" } else { "control rec" },
                        aria_label: if cam.recording.is_some() { "Stop recording" } else { "Start recording" },
                        disabled: !cam.ready || cam.busy,
                        onclick: move |_| state.write().camera_record(),
                        span { class: "control-icon", span { class: "rec-dot" } }
                        span { class: "control-label",
                            if cam.recording.is_some() { "{rec_time}" } else { "REC" }
                        }
                    }
                }
                button {
                    class: "control",
                    aria_label: "Retake this slide",
                    onclick: move |_| state.write().action("retake"),
                    span { class: "control-icon", "↺" }
                    span { class: "control-label", "Retake" }
                }
                button {
                    class: "control",
                    aria_label: "Back one sentence",
                    onclick: move |_| state.write().action("back_sentence"),
                    span { class: "control-icon", "↶" }
                    span { class: "control-label", "Sentence" }
                }
                button {
                    class: "control",
                    aria_label: "Previous slide",
                    disabled: number <= 1,
                    onclick: move |_| state.write().action("previous"),
                    span { class: "control-icon", "‹" }
                    span { class: "control-label", "Back" }
                }
                button {
                    class: if running { "play paused" } else { "play" },
                    onclick: move |_| state.write().action("toggle"),
                    if session.phase == Phase::Rolling {
                        "Cancel"
                    } else if running {
                        "Pause"
                    } else if session.phase == Phase::Finished {
                        "Again"
                    } else if session.phase == Phase::Holding {
                        "Next"
                    } else if session.phase == Phase::Ready {
                        "Start"
                    } else {
                        "Resume"
                    }
                }
                button {
                    class: "control",
                    aria_label: "Next slide",
                    disabled: session.phase == Phase::Finished,
                    onclick: move |_| state.write().action("next"),
                    span { class: "control-icon", "›" }
                    span { class: "control-label", "Next" }
                }
            }
        }
    }
}
#[component]
fn SettingSlider(
    mut state: Signal<Ui>,
    label: String,
    field: String,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
) -> Element {
    let shown = if step >= 1.0 { format!("{value:.0}") } else { format!("{value:.1}") };
    rsx! {
        label { class: "setting-slider",
            span {
                "{label}"
                b { "{shown}" }
            }
            input {
                r#type: "range",
                aria_label: "{label}",
                min: "{min}",
                max: "{max}",
                step: "{step}",
                value: "{value}",
                oninput: move |e| {
                    if let Ok(v) = e.value().parse() {
                        let mut ui = state.write();
                        match field.as_str() {
                            "font" => ui.settings.font_size = v,
                            "margins" => ui.settings.margins = v,
                            "spacing" => ui.settings.line_spacing = v,
                            "guide" => ui.settings.guide = v,
                            "countdown_secs" => ui.settings.countdown_secs = v,
                            "pre_roll_secs" => ui.settings.pre_roll_secs = v,
                            "speaking_wpm" => ui.settings.speaking_wpm = v,
                            "highlight_lead" => ui.settings.highlight_lead = v,
                            "lost_place_secs" => ui.settings.lost_place_secs = v,
                            _ => {}
                        }
                        ui.save_settings();
                        ui.follow = true;
                    }
                },
            }
        }
    }
}
#[component]
fn SettingSwitch(mut state: Signal<Ui>, label: String, field: String, on: bool) -> Element {
    rsx! {
        button {
            class: "switch-row",
            role: "switch",
            aria_checked: "{on}",
            onclick: move |_| {
                let mut u = state.write();
                match field.as_str() {
                    "guide" => u.settings.show_guide = !u.settings.show_guide,
                    "mirror_x" => u.settings.mirror_x = !u.settings.mirror_x,
                    "mirror_y" => u.settings.mirror_y = !u.settings.mirror_y,
                    "hold_at_end" => u.settings.hold_at_end = !u.settings.hold_at_end,
                    "sync_flash" => u.settings.sync_flash = !u.settings.sync_flash,
                    "lost_hint_popup" => u.settings.lost_hint_popup = !u.settings.lost_hint_popup,
                    "voice_resync" => u.settings.voice_resync = !u.settings.voice_resync,
                    "volume_keys" => u.settings.volume_keys = !u.settings.volume_keys,
                    "script_grammar" => u.settings.script_grammar = !u.settings.script_grammar,
                    _ => {}
                }
                u.save_settings();
            },
            span { "{label}" }
            span { class: if on { "switch on" } else { "switch" }, span {} }
        }
    }
}
#[component]
fn Overlays(mut state: Signal<Ui>) -> Element {
    // Borrowed, not cloned: this renders on every state write, and a clone
    // would copy the whole library each time.
    let ui = state.read();
    let end_text = end_of_slide_text(&ui.settings);
    rsx! {
        // Outside .prompt-mirror, whose transform would confine a fixed child.
        if now() < ui.flash_until {
            div { class: "sync-flash" }
        }
        if ui.help {
            div { class: "modal-backdrop",
                div {
                    class: "modal",
                    role: "dialog",
                    aria_modal: "true",
                    aria_label: "Setup and help",
                    div { class: "modal-heading",
                        span { class: "eyebrow", "MAKE YOURSELF AT HOME" }
                        button {
                            class: "icon-button",
                            aria_label: "Close help",
                            onclick: move | _ | state
                                    .write().help = false,
                            "×"
                        }
                    }
                    h2 {
                        "From your desk"
                        br {}
                        "to your next take."
                    }
                    ol {
                        li {
                            "Keep RustyPrompter open on your PC. Allow Private networks if Windows Firewall asks."
                        }
                        li { "Connect your PC and tablet to the same private Wi-Fi network." }
                        li {
                            "On your tablet, choose Connect to PC. Enter the address and six-digit code shown in the studio."
                        }
                        li { "Choose a script and tap Start. Your voice sets the pace." }
                    }
                    if !ui.native {
                    p {
                        strong { "No tablet? " }
                        "Read on this PC follows your voice with the PC’s microphone, using the same offline voice model. Press F11 or ⛶ for full screen. If nothing is heard, allow desktop apps to use the microphone in Windows Settings › Privacy & security › Microphone."
                    }
                    }
                    div { class: "help-note",
                        strong { "A little room to be yourself." }
                        p {
                            "Pauses and short ad-libs are fine. Reaching the end of the spoken text {end_text}. If you skip the entire ending, tap Next."
                        }
                    }
                    p {
                        "Put directions in [brackets]. Edits made during a take wait until Pause or completion. Cached scripts and voice following work without Wi-Fi or the PC."
                    }
                    p {
                        "Numbers can be spoken naturally: say “John three sixteen” for John 3:16, “five dollars” for $5 and “twenty first” for 21st."
                    }
                    p {
                        "Countdown before a take: set it in Reading settings for a 3-2-1 countdown before each take, ending in a white flash you can use to sync a separate camera. Tap Start now to skip it. The microphone opens when the countdown starts, so the first time you use voice following the permission prompt appears during the countdown; once you allow it, the countdown starts again."
                    }
                    p {
                        strong { "Remote & keys. " }
                        "A Bluetooth clicker, pedal or keyboard can drive the prompter. Page Down, Right or Down arrow: start or next slide; hold it to pause or resume. Page Up, Left or Up arrow: back one sentence; hold it to retake the slide. Space or Enter: start or pause. B or the period key (a clicker’s blank-screen button): pause. On the tablet, media keys work too (play/pause, play, pause, next and previous track), and the volume keys can act as Next and Back if you turn on “Volume keys act as Next and Back”. Keys do nothing while a settings sheet or this help is open."
                    }
                    p {
                        "Backup keeps your slides in an editable JSON file. Export text gives you a plain-text copy. Import accepts both. The Windows database lives in %LOCALAPPDATA%\\RustyPrompter."
                    }
                    p {
                        "Built with Rust and Dioxus. Offline recognition by Vosk. License notices are included with your downloads. Audio is not recorded or uploaded. Sync is intended for a trusted private LAN."
                    }
                    if !ui.native {
                        button {
                            class: "danger secondary",
                            onclick: move |_| {
                                state.write().confirm = Some("unpair".into());
                                state.write().help = false;
                            },
                            "Disconnect paired tablets"
                        }
                    }
                }
            }
        }
        if ui.pairing {
            div { class: "sheet-backdrop",
                div {
                    class: "sheet connect-sheet",
                    role: "dialog",
                    aria_modal: "true",
                    aria_label: "Connect to PC",
                    div { class: "sheet-bar",
                        button {
                            class: "round-button",
                            aria_label: "Close",
                            onclick: move |_| state.write().pairing = false,
                            "‹"
                        }
                        h2 { "Connect to PC" }
                        span {}
                    }
                    ol { class: "steps",
                        li { "Open RustyPrompter on your PC." }
                        li { "Keep this phone on the same Wi-Fi." }
                        li { "Type the IP and code shown on the PC. No http needed." }
                    }
                    label { class: "field",
                        span { "PC IP address" }
                        input {
                            aria_label: "PC IP address",
                            r#type: "text",
                            inputmode: "decimal",
                            autocomplete: "off",
                            autocapitalize: "off",
                            spellcheck: "false",
                            maxlength: 21,
                            placeholder: "192.168.1.5",
                            value: "{ui.address}",
                            oninput: move |e| state.write().address = ip_only(&e.value()),
                        }
                    }
                    label { class: "field",
                        span { "6-digit code" }
                        input {
                            class: "code-input",
                            aria_label: "Pairing code",
                            inputmode: "numeric",
                            autocomplete: "one-time-code",
                            maxlength: 6,
                            placeholder: "••••••",
                            value: "{ui.pair_code}",
                            oninput: move |e| {
                                let digits: String = e.value().chars().filter(|c| c.is_ascii_digit()).take(6).collect();
                                state.write().pair_code = digits;
                            },
                        }
                    }
                    if !ui.message.is_empty() {
                        p { class: "form-error", role: "alert", "{ui.message}" }
                    }
                    button {
                        class: "primary wide big",
                        disabled: ui.pair_busy || ui.address.trim().is_empty() || ui.pair_code.len() != 6,
                        onclick: move |_| {
                            let mut u = state.write();
                            u.pair_busy = true;
                            u.message.clear();
                            native_call(
                                "pair",
                                &json!({ "address" : u.address, "code" : u.pair_code }).to_string(),
                            );
                        },
                        if ui.pair_busy {
                            "Connecting…"
                        } else {
                            "Connect"
                        }
                    }
                    p { class: "hint",
                        "Won’t connect? Allow RustyPrompter in Windows Firewall (Private networks), and turn off VPN or guest Wi-Fi on either device."
                    }
                }
            }
        }
        if ui.settings_open {
            div {
                class: "sheet-backdrop",
                onclick: move |_| state.write().settings_open = false,
                div {
                    class: "sheet settings-sheet",
                    role: "dialog",
                    aria_modal: "true",
                    aria_label: "Reading settings",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "sheet-bar",
                        span {}
                        h2 { "Reading settings" }
                        button {
                            class: "round-button",
                            aria_label: "Close settings",
                            onclick: move |_| state.write().settings_open = false,
                            "×"
                        }
                    }
                    h3 { class: "setting-section", "Text" }
                    SettingSlider {
                        state,
                        label: "Text size",
                        field: "font",
                        value: ui.settings.font_size,
                        min: 22.0,
                        max: 90.0,
                        step: 1.0,
                    }
                    SettingSlider {
                        state,
                        label: "Line spacing",
                        field: "spacing",
                        value: ui.settings.line_spacing,
                        min: 1.0,
                        max: 2.4,
                        step: 0.1,
                    }
                    SettingSlider {
                        state,
                        label: "Side margins",
                        field: "margins",
                        value: ui.settings.margins,
                        min: 2.0,
                        max: 20.0,
                        step: 1.0,
                    }
                    SettingSlider {
                        state,
                        label: "Reading line position",
                        field: "guide",
                        value: ui.settings.guide,
                        min: 15.0,
                        max: 60.0,
                        step: 1.0,
                    }
                    h3 { class: "setting-section", "Screen" }
                    if ui.native {
                    div { class: "setting-group",
                        span { class: "setting-name", "Screen rotation" }
                        div { class: "segmented", role: "radiogroup",
                            {
                                [("auto", "Auto"), ("portrait", "Portrait"), ("landscape", "Landscape")]
                                    .into_iter()
                                    .map(|(value, label)| {
                                        let on = ui.settings.orientation == value;
                                        rsx! {
                                            button {
                                                key: "{value}",
                                                class: if on { "on" } else { "" },
                                                role: "radio",
                                                aria_checked: "{on}",
                                                onclick: move |_| {
                                                    let mut u = state.write();
                                                    u.settings.orientation = value.into();
                                                    u.save_settings();
                                                },
                                                "{label}"
                                            }
                                        }
                                    })
                            }
                        }
                    }
                    }
                    div { class: "setting-group switches",
                        SettingSwitch { state, label: "Show reading line", field: "guide", on: ui.settings.show_guide }
                        SettingSwitch { state, label: "Mirror left–right", field: "mirror_x", on: ui.settings.mirror_x }
                        SettingSwitch { state, label: "Flip upside down", field: "mirror_y", on: ui.settings.mirror_y }
                    }
                    h3 { class: "setting-section", "Starting and ending a slide" }
                    div { class: "setting-group switches",
                        SettingSwitch { state, label: "Hold at end of slide", field: "hold_at_end", on: ui.settings.hold_at_end }
                    }
                    if !ui.settings.hold_at_end {
                        SettingSlider {
                            state,
                            label: "Countdown to next slide (s)",
                            field: "countdown_secs",
                            value: ui.settings.countdown_secs,
                            min: 1.0,
                            max: 15.0,
                            step: 1.0,
                        }
                    }
                    SettingSlider {
                        state,
                        label: "Countdown before a take (s)",
                        field: "pre_roll_secs",
                        value: ui.settings.pre_roll_secs,
                        min: 0.0,
                        max: 10.0,
                        step: 1.0,
                    }
                    if ui.settings.pre_roll_secs > 0.0 {
                        div { class: "setting-group switches",
                            SettingSwitch { state, label: "White flash when the take starts", field: "sync_flash", on: ui.settings.sync_flash }
                        }
                    }
                    h3 { class: "setting-section", "Voice following" }
                    SettingSlider {
                        state,
                        label: "Microphone delay (s) · raise if the text lags your voice",
                        field: "highlight_lead",
                        value: ui.settings.highlight_lead,
                        min: 0.0,
                        max: 2.0,
                        step: 0.1,
                    }
                    SettingSlider {
                        state,
                        label: "Speaking pace (wpm)",
                        field: "speaking_wpm",
                        value: ui.settings.speaking_wpm,
                        min: 80.0,
                        max: 240.0,
                        step: 5.0,
                    }
                    div { class: "setting-group switches",
                        SettingSwitch { state, label: "Show next words if I lose my place", field: "lost_hint_popup", on: ui.settings.lost_hint_popup }
                    }
                    if ui.settings.lost_hint_popup {
                        SettingSlider {
                            state,
                            label: "Show them after (s)",
                            field: "lost_place_secs",
                            value: ui.settings.lost_place_secs,
                            min: 2.0,
                            max: 15.0,
                            step: 1.0,
                        }
                    }
                    div { class: "setting-group switches",
                        SettingSwitch { state, label: "Follow me when I re-read", field: "voice_resync", on: ui.settings.voice_resync }
                        if ui.native {
                            SettingSwitch { state, label: "Volume keys act as Next and Back", field: "volume_keys", on: ui.settings.volume_keys }
                        }
                        SettingSwitch { state, label: "Listen only for this script’s words (beta)", field: "script_grammar", on: ui.settings.script_grammar }
                    }
                    if ui.session.is_some() {
                        button {
                            class: "ghost-button wide",
                            aria_label: "Restart slide set from the top",
                            onclick: move |_| {
                                let mut u = state.write();
                                u.action("restart");
                                u.settings_open = false;
                            },
                            "From the top"
                        }
                    }
                    button {
                        class: "primary wide big",
                        onclick: move |_| state.write().settings_open = false,
                        "Done"
                    }
                }
            }
        }
        if let Some(kind) = ui.confirm.clone() {
            div { class: "modal-backdrop",
                div {
                    class: "modal",
                    role: "dialog",
                    aria_modal: "true",
                    aria_label: "Confirm action",
                    h2 {
                        if kind == "unpair" {
                            "Disconnect paired tablets?"
                        } else if kind == "script" {
                            "Delete this script?"
                        } else {
                            "Delete this slide?"
                        }
                    }
                    p {
                        if kind == "unpair" {
                            "Cached scripts stay on the tablet. It will need the new code to sync again."
                        } else {
                            "This removes the selected content. Export a backup first if you want to keep it."
                        }
                    }
                    div { class: "modal-actions",
                        button {
                            class: "secondary",
                            onclick: move |
                                    _ | state.write().confirm = None,
                            "Keep it"
                        }
                        button {
                            class: "primary destructive",
                            onclick: move |_| {
                                let action = kind.clone();
                                if action == "script" && state.read().native {
                                    state.write().delete_tablet_script();
                                    return;
                                }
                                spawn(async move {
                                    if action == "slide" {
                                        let mut u = state.write();
                                        let i = u.selected_slide;
                                        u.edit(|s| {
                                            if i < s.slides.len() {
                                                s.slides.remove(i);
                                            }
                                        });
                                        u.selected_slide = u
                                            .selected_slide
                                            .min(
                                                u.script().map(|s| s.slides.len().saturating_sub(1)).unwrap_or(0),
                                            );
                                        u.confirm = None;
                                    } else {
                                        let request = {
                                            let u = state.read();
                                            if u.dirty {
                                                None
                                            } else if action == "unpair" {
                                                Some((String::from("/api/unpair"), "POST", None))
                                            } else {
                                                u.script()
                                                    .map(|s| (
                                                        format!("/api/scripts/{}?revision={}", s.id, s.revision),
                                                        "DELETE",
                                                        Some(s.id.clone()),
                                                    ))
                                            }
                                        };
                                        if let Some((path, method, deleted)) = request {
                                            // Closed before the request, so a second
                                            // click cannot send it again.
                                            state.write().confirm = None;
                                            match fetch_json(&path, method, None).await {
                                                Ok(_) => {
                                                    // The script the request named, not
                                                    // whatever is selected by now.
                                                    if let Some(id) = deleted {
                                                        let mut u = state.write();
                                                        u.library.scripts.retain(|s| s.id != id);
                                                        if u.selected == id {
                                                            u.selected = u
                                                                .library
                                                                .scripts
                                                                .first()
                                                                .map(|s| s.id.clone())
                                                                .unwrap_or_default();
                                                            u.selected_slide = 0;
                                                        }
                                                    }
                                                }
                                                Err(e) => state.write().message = e,
                                            }
                                        } else {
                                            state.write().message = "Wait for your changes to finish saving first."
                                                .into();
                                            state.write().confirm = None;
                                        }
                                    }
                                });
                            },
                            if kind == "unpair" {
                                "Disconnect"
                            } else {
                                "Delete"
                            }
                        }
                    }
                }
            }
        }
        if let Some(recovery) = &ui.recovery {
            div { class: "modal-backdrop",
                div {
                    class: "modal",
                    role: "dialog",
                    aria_modal: "true",
                    aria_label: "Recover unsaved draft",
                    span { class: "eyebrow", "NOTHING LOST" }
                    h2 { "Pick up where you left off?" }
                    p {
                        "There’s an unsaved draft of “{recovery.title}” from your previous session."
                    }
                    div { class: "modal-actions",
                        button {
                            class: "secondary",
                            onclick: move |_| {
                                local_set("rusty:draft", "");
                                state.write().recovery = None;
                            },
                            "Discard draft"
                        }
                        button {
                            class: "primary",
                            disabled: ui.code.is_empty(),
                            onclick: move |_| {
                                let mut u = state.write();
                                if let Some(mut s) = u.recovery.take() {
                                    let saved = u.library.scripts.iter().find(|x| x.id == s.id).cloned();
                                    match saved {
                                        // Already saved as drafted: nothing to restore.
                                        Some(x) if x.title == s.title && x.slides == s.slides => {
                                            local_set("rusty:draft", "");
                                            u.selected = x.id;
                                            u.selected_slide = 0;
                                            return;
                                        }
                                        // Changed elsewhere since the draft was written:
                                        // keep both, the draft as a new script.
                                        Some(x) if x.revision != s.revision => {
                                            s.id = uuid();
                                            s.revision = 0;
                                            s.title = format!(
                                                "{} (recovered draft)",
                                                s.title.chars().take(182).collect::<String>(),
                                            );
                                            for slide in &mut s.slides {
                                                slide.id = uuid();
                                            }
                                        }
                                        Some(_) => u.library.scripts.retain(|x| x.id != s.id),
                                        // Deleted elsewhere, or never saved.
                                        None => s.revision = 0,
                                    }
                                    u.selected = s.id.clone();
                                    u.selected_slide = 0;
                                    u.library.scripts.push(s);
                                    u.changed();
                                }
                            },
                            "Restore draft"
                        }
                    }
                }
            }
        }
    }
}
