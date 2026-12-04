# Rusty Teleprompter

A voice-following teleprompter written in Rust. Write scripts on your PC, read them on an Android tablet, and the highlight follows your voice. Free, open source (Apache 2.0), no account, no subscription. Speech recognition runs on your own device, so it works offline and your voice never leaves your devices.

> The app installs as **RustyPrompter**.

## Features

**Voice following**
- Highlights the word you are saying. The highlight runs slightly ahead of the microphone (**Mic delay (s)**), and the next two words are lifted.
- Tolerates skipped words, "um", and short ad-libs. Repeated sentences don't make it leap. Re-reading a sentence moves the highlight back (**Follow re-reads**).
- Reads numbers as you say them: "John 3:16" becomes "John three sixteen", "$5" becomes "five dollars", "21st" becomes "twenty first".
- A slide finishes only when you say its last words.
- Text in `[square brackets]` is shown but not read.

**Recording**
- Tap 🎥 for the camera behind your script, then **REC**. The video is you only; the script is not in it. Saved to Movies/RustyPrompter on Android, or Videos\RustyPrompter on the PC.
- **Retake** restarts the slide. **Sentence** steps back one sentence.
- Optional **Pre-roll (s)** countdown before each take, ending in a white **Sync flash** for lining up audio.
- At the end of a slide, count down to the next one (**Slide countdown (s)**, 1-15) or **Hold at end**.
- Bluetooth clicker and foot pedal support.

**Display**
- **Mirror** and **Flip** for teleprompter glass; adjust **Size**, **Spacing**, **Margins (%)**, **Line position (%)**, **Reading line** and **Rotation**.
- A dot shows when the app hears you. Optional **Lost-place hint** shows the next words when you stall.
- Time estimates per slide and per script, based on **Pace (wpm)**.

**Editing and sync**
- Edit on the PC while the tablet reads. Changes wait until you pause.
- Edit on the tablet too. Edits save immediately and sync when the PC is connected. If both sides changed, the tablet's version is kept as a copy.
- **Read** on the PC uses the PC microphone, with the same features.
- Import and export text or JSON backups.

## How it works

1. **Write on your PC.** Run the Windows app. It opens a script editor in your browser. Scripts are lists of slides and autosave.
2. **Connect your tablet.** On the same Wi-Fi, tap **Connect**, then enter the PC IP and the six-digit code shown on the PC.
3. **Read.** Open a script, tap **Start**, and talk.

Setup, controls and settings: **[INSTALL.md](INSTALL.md)**

## Remote control

Any Bluetooth clicker or pedal that acts like a keyboard works.

| Button | Tap | Hold (about 1 s) |
|---|---|---|
| Page Down / → / ↓ | Start, or next slide | Pause |
| Page Up / ← / ↑ | Back one sentence | Retake the slide |
| Space / Enter | Start or pause | — |

More keys, including media keys and the optional volume-key remote, are listed in [INSTALL.md](INSTALL.md#remote-keys-clicker-pedal-keyboard).

## Requirements

- **PC:** Windows 10 or 11.
- **Tablet:** Android 11 or newer. Tested target: Samsung Galaxy Tab A7 Lite.
- Same private Wi-Fi when syncing.

## Building it yourself

Requires Python 3.11. The scripts download the Rust, Android and linker toolchains into a local `.tools` folder and leave your PATH alone.

```powershell
python scripts\bootstrap.py
python scripts\android_tools.py
python scripts\build.py
```

The Windows zip and Android APK appear in `dist/`.

Run the tests:

```powershell
python scripts\task.py cargo test -p rusty-core -p rusty-companion -p rusty-ui
```

## What's inside

| Folder | What it is |
|---|---|
| `crates/core` | Rust engine: voice matching, number reading, playback and countdown logic. |
| `crates/ui` | The interface, in Rust with [Dioxus](https://dioxuslabs.com), compiled to WebAssembly. Same UI on PC and tablet. |
| `crates/companion` | Windows app: stores scripts and syncs them to the tablet. |
| `android` | Thin Android wrapper: shows the interface and runs [Vosk](https://alphacephei.com/vosk/) offline speech recognition. |

Matching, timing and playback all live in Rust; the Android code only passes microphone and button events.

## Privacy and security

- Speech recognition never uses a cloud service.
- The script editor accepts connections from the PC itself only. Paired tablets can read and edit scripts; a tablet edit is rejected if the PC has a newer version.
- Sync is for private networks and is not encrypted. Do not expose port 8766 to the internet.

## Status

Automated tests cover the engine, PC server and interface ([VALIDATION.md](VALIDATION.md)). Long real-world tablet sessions are still being tested.

## License

[Apache License 2.0](LICENSE). Commercial use is allowed; if you share or sell a derived version, include the [NOTICE](NOTICE) file.

Third-party components are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
