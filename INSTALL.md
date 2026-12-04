# Install RustyPrompter

RustyPrompter is a separate app from PromptLocal, which stays installed and untouched. No subscription, account, paid speech API or hosting is needed.

## Windows

1. Extract **RustyPrompter-Windows.zip**. Keep the executable, the `web` folder and the other files together.
2. Open **RustyPrompter.exe**. The script studio opens in your browser and a small companion status window stays open (keep it open while syncing).
3. If Windows Firewall asks, allow **Private networks**.
4. Click **New script** or **Example**. Write each slide in its own editor; use **+ Add slide**, **Duplicate**, **Delete** and the move arrows to organize slides.

Scripts autosave. **Backup** exports an editable JSON script. **Export text** makes a plain-text copy. **Import** accepts a JSON backup, or a `.txt` file as one slide. Limits: 2 MB per file, 500 slides, 100,000 characters per slide. **Read** in the studio reads the script on the PC using the PC microphone (grant it under Windows Settings › Privacy › Microphone).

Data: `%LOCALAPPDATA%\RustyPrompter\rustyprompter.redb`. Close the companion before copying the folder as a full backup; use **Backup** for single scripts. PromptLocal's database is not imported.

## Galaxy Tab A7 Lite (Android 11 or newer)

1. Copy **RustyPrompter-Android.apk** to the tablet (USB, OneDrive, etc.).
2. Open it in Samsung My Files and allow installation when asked. The APK is locally signed, not from Google Play.
3. Open **RustyPrompter**. The example script works before pairing. First launch prepares the bundled offline English speech model.
4. Tap **Connect**, enter the **PC IP** and six-digit **Code** shown in the PC studio (Help). Both devices must be on the same private Wi-Fi/LAN. The port is **8766** (PromptLocal uses a different one).
5. Open a script, tap **Read ›**, then **Start**, and grant microphone permission. Voice following runs entirely on the tablet. **Edit** opens the script editor on the tablet.

The app displays its bundled Dioxus/Rust interface in Android System WebView, so keep WebView updated. It loads nothing from the PC or the internet.

Pairing troubleshooting: if the PC shows several addresses, use its Wi-Fi/LAN address. Guest Wi-Fi isolation, VPNs and Windows Firewall (Private networks) can block pairing. If the PC's address changes, connect again with the new one. Pairing tokens otherwise survive restarts. A new pairing code is created at each PC launch; already paired tablets don't need it.

## Reading

- Read naturally. Skipped words, fillers, short ad-libs and some recognition errors are tolerated. Silence never advances a slide. A slide completes only when its spoken ending is heard; if the recognizer misses it, tap **Next**.
- At the end of a slide, a countdown (**Slide countdown (s)**, default 5, 1-15) shows the next slide, which then starts listening automatically. **Now** skips the wait. With **Hold at end** on, the app waits at **Hold** until you tap **Next**.
- **Retake** restarts the slide as a new take and ignores earlier speech. **Sentence** steps back one sentence. **Back** and **Next** change slide. **Restart script** (in Settings during a read) returns to the first slide. The last slide shows **Done**; **Again** starts over.
- Pause freezes reading or the countdown. Retake, Sentence, Back and Next cancel the countdown.
- Drag to scroll. Tap a word to resume voice following there. **↓ Follow** returns to the current word.
- Put directions in `[square brackets]`: shown but not read. Empty slides and slides with only directions are skipped.
- Leaving the app stops the microphone and pauses the take. The screen stays awake while the app is open.
- Numbers are matched as spoken: "John three sixteen" for John 3:16, "five dollars" for $5, "twenty first" for 21st. If you say a number differently from how it's written (e.g. "two thousand twenty four" for 2024), type the words in the script.
- The dot beside the title lights when new speech is heard. If you keep speaking without the highlight moving, the optional **Lost-place hint** shows `Next: “…”` with **↶ Sentence** and **Dismiss**.
- The header shows time read and an estimate of time left. The studio shows an estimate per slide and per script.
- The studio **PREVIEW** and browser preview use manual navigation; offline voice recognition runs in the Android app, and **Read** on the PC uses the PC microphone.

### Settings (Aa)

Opening Settings pauses the read.

| Section | Setting | Notes |
|---|---|---|
| Text | **Size**, **Spacing**, **Margins (%)**, **Line position (%)** | Line position is where the current line sits (15-60). |
| Screen | **Rotation** | Auto, portrait or landscape. |
| | **Reading line**, **Mirror**, **Flip** | Mirror is horizontal, Flip is vertical. The countdown mirrors with the script. |
| Slides | **Hold at end** | Wait for **Next** instead of counting down. |
| | **Slide countdown (s)** | 1-15, default 5. |
| | **Pre-roll (s)** | 0-10, default 0 (off). See below. |
| | **Sync flash** | White flash when a take starts after a pre-roll. |
| Voice | **Mic delay (s)** | 0-2, default 0.8. How far the highlight runs ahead of the microphone, which always hears late. Raise it if the highlight trails your voice, lower it if it gets ahead. |
| | **Pace (wpm)** | 80-240, default 150. Used for time estimates only. |
| | **Lost-place hint**, **Hint delay (s)** | Off by default; delay 2-15, default 5. |
| | **Follow re-reads** | On by default. Moves the highlight back when you re-read earlier text. |
| | **Volume keys: next / sentence back** | Tablet only, off by default. |
| | **Script-only vocabulary (beta)** | Tablet only, off by default. Limits recognition to the script's words; restarts the microphone when toggled or when the script changes. Falls back to the full vocabulary with a message for very large scripts or if the model can't build it. |

Older saved settings load with these defaults.

### Pre-roll

With **Pre-roll (s)** above 0, Start, resuming a paused read, Retake, Sentence and starting again after Done show a countdown before listening begins, ending in a white **Sync flash** (a separate camera can use it to line up audio). **Skip** skips the rest. Pausing during a pre-roll and resuming plays the full pre-roll again. Automatic slide changes never pre-roll; changing slides manually during one restarts it on the new slide. Resuming a paused end-of-slide countdown or hold doesn't pre-roll.

The microphone opens when the pre-roll starts, so the first time you use voice following, Android's microphone permission prompt appears during the countdown. The prompt pauses the take; once you allow it, the countdown restarts. Speech during the countdown is ignored.

### Remote keys (clicker, pedal, keyboard)

Pair a Bluetooth clicker or pedal that acts as a keyboard with the tablet (or use a PC keyboard in the browser). Keys work only while the prompter is shown and no settings sheet, help or dialog is open.

| Key | Press | Hold (about 1 s) |
|---|---|---|
| Page Down, Right, Down, Next track | Start, or next slide | Pause / resume |
| Page Up, Left, Up, Previous track | Back one sentence | Retake the slide |
| Space, Enter, Play/Pause | Start or pause | — |
| Play | Start or resume | — |
| Pause, B, period (a clicker's blank-screen button) | Pause | — |
| Volume up / down (only with **Volume keys: next / sentence back** on; tablet only) | Like Page Down / Page Up | Like Page Down / Page Up |
| F11 (PC browser) | Full screen | — |

A repeat of the same action within 0.4 s is ignored, so a bouncy clicker can't skip slides, and a second Next right after Start doesn't cancel the pre-roll. After Done, Next starts again from the first slide. Media keys are reliable on the tablet only; desktop browsers usually keep them for the OS. A large toast confirms each remote action.

### Record yourself

On the reading screen, tap **🎥**. The camera shows behind the script with a dark tint. **⇄** switches front/back camera (remembered). Tap the red **REC** button to record and again to stop; it shows the elapsed time.

- The saved video is the camera only; the script is never in it.
- **Android:** allow camera and microphone the first time. Videos are MP4 in the gallery under **Movies/RustyPrompter**. Switching to another app stops and saves the recording; the camera returns when you come back.
- **PC (Read):** the browser asks for camera and microphone once. RustyPrompter.exe saves videos to **Videos\RustyPrompter** (MP4 in Edge and Chrome; Firefox makes WebM, which some players can't seek). Video is saved every second, so closing the browser keeps what was recorded. Use Edge or Chrome.
- Leaving the reading screen also stops and saves. Voice following keeps working while you record.

## Edits, offline use and privacy

While reading, the tablet keeps the current script revision stable, including following slides and countdowns. PC edits wait until you pause or finish (the tablet shows **PC edits · pause to apply**). On applying, it stays on the same slide and finds a unique phrase around the previous position; if that text was removed or is ambiguous, it resets to the slide's start. If the slide was deleted, it selects the first non-empty slide. If a script is deleted on the PC, the tablet shows **Script removed on PC**.

Tablet edits save on the tablet immediately and sync when connected. If the same script changed on both sides, the tablet's version is kept as a copy.

After syncing, reading continues with Wi-Fi off and the PC shut down. Scripts are cached privately on the tablet. Microphone audio is never recorded or uploaded. Sync uses authenticated HTTP/WebSocket on your private LAN; it is not encrypted, and no router port forwarding is needed or supported.

**Help** on the PC lists the studio and key reference, plus **Unpair tablets**. Cached scripts stay on an unpaired tablet, but it must pair again to receive edits.

## Upgrading

Slides containing numbers are now split into words differently, so the reading position saved by the previous release is not restored: the last script you read opens at its first slide, once, on first open after the upgrade.

Keep a private copy of **RustyPrompter-Signing-Backup.zip**, which the build writes to `.signing-backup\` in the source folder (never the release folder). It holds the key and password needed to install future APK upgrades without losing app data. Don't publish it. Restore it into `.signing` before building an update if that folder was lost.

## Physical-device check

Before a shoot, install on the actual A7 Lite and read for **30 minutes** at your normal microphone distance. Check voice latency, skipped words and sentences, pauses, ad-libs, all four mirror combinations, both orientations, countdown pause/resume and a mid-take PC edit. If you use them, also check your clicker or pedal (press and hold), pre-roll and sync flash on your camera, and Script-only vocabulary. Automated desktop tests don't replace this.

## Rebuild

With Python 3.11, run `python scripts\bootstrap.py`, `python scripts\android_tools.py`, then `python scripts\build.py` from the source folder. Tools download into the parent workspace's `.tools` directory; no global Rust install or PATH edit is needed.
