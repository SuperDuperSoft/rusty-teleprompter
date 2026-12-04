# RustyPrompter validation

## Voice following, rebuilt — November 12, 2026

Two problems were reported: on long slides the highlight could leap far ahead, and it always trailed the voice by several words.

### What was wrong

- **The leap** was reproduced exactly with a simulated reader on a 600-word slide that says "The grace of God is not something we earn" twice, 480 words apart. The recognizer repeats its unchanged partial several times a second; the old tracker counted the repeat as a second sighting and matched the same already-used words to the far copy. One step of 485 words, on every run, even with a perfect microphone.
- **The lag** was built in: the screen showed the last word the microphone had confirmed, and a word only counted once a later partial repeated it. In the simulation that position was 2 or more words behind the voice about 90% of the time.

### What changed

- **Tracker:** each partial is lined up against the script from where the utterance began, so every heard word is used once; an unchanged partial is not evidence; the next words commit at once, and only a real skip ahead has to prove itself with several distinctive words (and be seen again in a longer partial).
- **Cursor:** the screen now shows the word being said. It runs ahead of the heard words at the reader's measured pace, allows for the reader's usual pause between sentences (learned as they read), holds still when they go quiet, and is never more than 3 words past what was heard.
- **Screen:** the highlighted word is the cursor; the next two words are lifted; scrolling follows the cursor.

### Automated checks

- **352 Rust tests** pass (core and companion), clippy clean. The existing guards still pass unchanged: far-jump tests, end-of-slide tests, back-resync tests, and the 64-event offline Vosk replay. 9 tests that pinned the old "wait for a repeat" behaviour were rewritten for the new rules.
- **New simulator tests** (`crates/core/tests/following.rs`, seeded, 4 readings of the 600-word slide each): typical microphone (10% wrong words, 3% dropped, 0.3–0.6 s late): cursor on the word being said or up to 2 ahead 78% of the time, within one word 95%, 2+ words behind 5% (the old screen position: 89%), 4+ ahead 0.2%, biggest single step 8 words (old: 485). Also held to limits: fast (190 wpm) and slow (110 wpm) readers, a 40-word skip, re-reading a sentence, a 12-word ad-lib, clean and bad microphones.
- **Fuzz tests**: random speech, seeks, retakes and slide changes never panic, never leave the range, and the cursor stays within 3 words of the heard words.

### Required on hardware — NOT yet claimed

The simulator's microphone is modelled on the recorded Vosk replay, but nothing below has been run on a device:

- Galaxy S26 and Tab A7 Lite, and reading on the PC: the highlight sits on the word being said; if it trails or leads, the **Mic delay (s)** setting corrects it (each device's recognizer is late by a different amount).
- A long real script with repeated phrases: no leap.
- Skipping a paragraph and re-reading a sentence are still followed.

## Camera recording — November 5, 2026

### Automated checks

- **8 recording-name tests** (core) and **8 recording upload tests** (companion: chunks append in order, out-of-order or repeated chunks refused, old files never appended to, part 0 never overwrites, later parts need part 0, unsafe names/extensions rejected, local editor only, 5 MB chunks accepted) passed, plus the videos-folder path test. All existing core and server tests still pass (287 total). Two independent code reviews (Android; UI/JS/companion) were run and their findings fixed: stale camera session callbacks, texture release, voice surviving the camera permission dialog, one permission dialog at a time, 180° turns, orientation locked while recording, open/close races, stuck REC button, same-second names (Name_2).
- The UI crate type-checks with the camera controls (checked natively; the wasm build runs in `scripts/build.py`).
- `MainActivity.kt` compiles with Kotlin 2.1.20 against android-35 with no new warnings.
- End to end in headless Chromium with a fake camera against the real companion: open, record 3.5 s, stop → saved; record then close while recording → saved and closed. Both files are valid MP4 (1920×1080 + audio). This Chromium has no H.264 encoder and chose VP9-in-MP4; Edge/Chrome pick H.264.

### Required on hardware — NOT yet claimed

- **Galaxy S26:** voice following keeps working while recording (mic shared between VOICE_RECOGNITION and CAMCORDER).
- Front and back camera, portrait and landscape: preview is upright, fills the screen without stretching, front preview is mirrored, saved video is upright and not mirrored.
- Switching apps mid-recording saves the video and the camera reopens on return.
- First-run permission prompts for camera (and microphone) and the "denied" message.
- PC Edge/Chrome: recording saved to Videos\RustyPrompter as H.264 MP4 and plays in the Windows Media Player app.

## Releases B and C — November 2, 2026

### Automated checks

- **242 shared Rust engine tests** passed on the final code after the review fixes: cleanup 10, endings 12, estimate 13, feedback 15, grammar 8, highlight 4, hold 20, jumps 11, numbers 23, playback 37, preroll 29, remote 22, resync 21, retakes 17. These include the regression tests for the review fixes (ASCII ordinal suffixes, decimal dollar amounts, common-word slide tails, ignoring read-ahead repeats during back resync, the roll guard and roll_ms clearing, among others). New areas: number and verse normalization, hypothesis cleanup, tracker outcome and guarded end-of-slide, voice backward resync, 3-2-1 pre-roll and Forward, heard dot and lost-place timing, run-time estimates, the remote key mapper (hold, debounce, stuck keys, down/up-pair clickers) and the script vocabulary / `[unk]` handling.
- The **64-event offline Vosk replay** still reaches the correct ending, and never triggers a backward resync.
- **18 Rust server integration tests** passed.
- **4 UI unit tests** (remote toast text) passed natively.
- Clippy passed with warnings treated as errors for core, companion and tests, and for the UI crate on wasm32 (re-run on the final code).
- The Dioxus/WASM bundle built and the Android release build (lintRelease and assembleRelease) passed, both re-run on the final code.

### Browser checks (QA page with the test adapter)

Run in the built-in browser on the real Dioxus/WASM bundle with the unshipped QA adapter:

- Home row and prompter header show estimates ("about 8 min", "~7:22 left") and take time.
- Pedal tap started reading; a partial lit the heard dot, which went back to the listening pulse after it; `[unk]`-only speech neither moved the highlight nor lit the dot.
- Mumbling without progress showed the lost-place hint with the next words; Dismiss hid it.
- Bouncy clicker (25 down/up pairs in 1 s) advanced exactly one slide; Pedal hold retook the slide (new take, microphone reset); B paused.
- Pre-roll 3 s (earlier UI wording; the overlay now has a single **Skip** button): overlay "Starting in 3", "Take N", Start now and Cancel; the microphone stayed open and received one reset with the same take when the roll ended; the white sync flash showed for about 300 ms. Retake rolled again; Start now ended the roll with a reset and flash; Cancel paused and stopped the microphone; resuming rolled the full pre-roll again.
- New settings saved to local storage with their defaults; turning on Script-only vocabulary sent the vocabulary JSON to the fake native host, turning it off sent an empty grammar.
- Earlier task checks (render rate on a 1000-word slide, real-keyboard keys and modifier passthrough, the non-native Preview key path, the "too large" vocabulary message, Studio estimates) were done when those features were built and are not repeated here.
- Not checked in the browser: a lost-place hint on a slide with a [stage cue] (the QA library has no cues; the hint is built from word indices only).

## Release A — October 29, 2026

### Automated checks

- **85 shared Rust engine tests** passed (highlight 4, hold 17, jumps 11, playback 36, retakes 17), covering: omitted words, fillers, skipped sentences, unrelated speech, repeated phrases, stable/revised partials, final-result context, numeric words, UTF-8 offsets, directions, navigation, empty slides, exact countdown duration, countdown pause/resume, pending-revision rules, saved-position behavior, faster highlight commit, retake and take counter, Back a sentence, Hold at end of slide and 1–15 s countdown lengths.
- Includes replay of **64 actual offline Vosk recognition events** from a generated English speech fixture. The Rust matcher reaches the correct ending despite omissions and recognition errors.
- **18 Rust server integration tests** passed: authenticated local editing, denial of remote editor access, optimistic revision checks, concurrent saves, slide ordering, input limits, pairing/rate limiting, token persistence/revocation and real WebSocket library syncing.
- Rust Clippy passed with warnings treated as errors for the core, companion and tests.
- Android release compilation and lint passed. Remaining Android lint warnings concern fixed English UI messages in the small platform adapter.
- Packaged Windows executable smoke test passed using a temporary database: native Rust startup, redb persistence, local editor authentication, bundled interface, pairing and revocation.

### Browser checks using the actual Dioxus/WASM application

- Created scripts and separate slides, typed titles/bodies, autosaved, reordered, and reloaded to verify persistence.
- Exported a structured JSON backup and imported it again, preserving all three slides and their order.
- Tested the real shared tablet interface with a dedicated, unshipped adapter that supplies controlled Android-style speech/connection events. The Rust UI and engine themselves are unmodified.
- Verified that completing slide one starts a five-second countdown; pausing holds it beyond five seconds; resuming advances to slide two and starts listening.
- Verified queued PC edits remain outside the active take, then apply on Pause.
- Verified final-slide completion stops listening and displays Done.
- Verified normal, horizontal, vertical and combined mirroring through the displayed transform state.
- Verified a background-app event pauses reading and stops the audio request.
- Checked tablet-sized layout at 600 × 960 CSS pixels and the default desktop layout.

The fixture page is created only in the development test directory and is not included in either application download.

## Physical-device acceptance

Actual-device results are recorded here after installation when an authorized phone/tablet is available. Browser adapter tests do **not** establish microphone accuracy or performance on the A7 Lite.

The physical Galaxy Tab A7 Lite still requires a continuous **30-minute read** with the actual microphone distance, noise conditions and screen orientation. Check startup, pairing over the real Wi-Fi, voice lag, skipped words/sentences, pauses/ad-libs, all mirror combinations, countdown pause/resume, mid-take edits and operation with Wi-Fi/PC switched off.

### Required for Release A (reliable takes) — NOT yet claimed

These items need the physical Galaxy Tab A7 Lite and have not been run:

- Timeout recovery: the microphone resumes by itself after a recognizer timeout or error.
- Reset at slide change without losing the first spoken words of the new slide.
- The microphone stays open through the countdown and through Hold at end of slide.
- After Retake or Sentence, words spoken just before the tap don't move the highlight (speech decoded right after the recognizer reset can carry the new take).

### Required for Releases B and C — NOT yet claimed

These need real hardware (mostly the Galaxy Tab A7 Lite) and have not been run. Nothing below has been verified on a device:

- A real HID Bluetooth **clicker** and **pedal**: the first press after idle, the first press after a permission dialog, hold timing (about 0.9 s to pause/retake), and cheap clickers that send down/up pairs while held (must not skip slides).
- **Media keys** (play/pause, play, pause, next/previous track) forwarded on the tablet.
- **Volume keys** as remote: ignored by the app (normal volume) when the setting is off; Forward/Back only when it is on.
- **Pre-roll**: the first words spoken right after the roll are not lost, and the spoken or heard "3-2-1" is never matched to the script; the first-use microphone permission prompt during the roll restarts the roll once allowed.
- **Sync flash** clearly visible in footage from a separate camera.
- **Script-only vocabulary (beta)** on the A7 Lite with the bundled model: it builds, the recognizer build happens off the main thread (no UI freeze), switching it on/off and changing scripts restarts listening correctly, and the fallback message appears if the build fails.
- How Vosk actually speaks **years and large numbers** ("two thousand twenty four" vs "twenty twenty four", "fifteen hundred") against the number rules.
- **Heard-dot render cost** on a 1000-word slide on the tablet (no visible lag while speaking).
- A **30-minute remote-driven session** (clicker or pedal only, no touches).
