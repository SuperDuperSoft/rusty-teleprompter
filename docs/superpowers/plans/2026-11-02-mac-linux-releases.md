# macOS and Linux Releases Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ship the PC companion for macOS and Linux alongside the Windows zip, so script editing and tablet pairing work the same on all three. The Android app does not change.

**Architecture:** The UI (`crates/ui`) is WASM and already platform-neutral; build it once and reuse `web-dist/` everywhere. The companion (`crates/companion`) is portable Rust (axum, redb, reqwest without TLS) except for four Windows assumptions: the `%LOCALAPPDATA%` data folder, the Win32 status window, the `web` folder next to the exe, and Windows-only wording. Fix those, then add packaging and a GitHub Actions build for the two new platforms. Windows and Android stay built locally with the existing scripts (the APK signing key never leaves this PC).

**Tech Stack:** Rust (rusty-companion), Python build scripts, GitHub Actions (`macos-14`, `ubuntu-24.04`, `ubuntu-24.04-arm`, `windows-latest` for tests only).

**Release:** v1.1.0 on `SuperDuperSoft/rusty-teleprompter`, adding `RustyPrompter-macOS.zip`, `RustyPrompter-Linux-x86_64.tar.gz` and `RustyPrompter-Linux-arm64.tar.gz` to the existing assets.

## What's Windows-only today

| Where | Problem on macOS/Linux |
|---|---|
| `crates/companion/src/main.rs` `run()` | Data folder is `LOCALAPPDATA`, which is unset, so scripts land in `./RustyPrompter` relative to wherever the app was launched. |
| `crates/companion/src/main.rs` `run()` | Without `window.rs` the app waits on Ctrl+C. Launched from Finder or a desktop menu there is no terminal, so it can't be quit and the editor can't be reopened. |
| `crates/companion/src/main.rs` `run()` | `webbrowser::open(...)?` aborts the whole app when no browser can be opened (headless Linux, SSH). |
| `crates/companion/src/main.rs` `web_folder()` | Looks for `web/` next to the binary. A macOS `.app` keeps resources in `Contents/Resources`. |
| `crates/companion/src/lib.rs` (lines ~285, ~347) | Errors say "RustyPrompter.exe" and "Windows ZIP". |
| `scripts/task.py` | Hard-codes w64devkit and `libgcc_eh.a`; `next()` raises `StopIteration` on any machine without them. |
| `scripts/bootstrap.py`, `scripts/bundle_ui.py` | Download Windows-only rustup, dx and wasm-bindgen binaries; call `curl.exe`. |
| `scripts/build.py` | Copies `rusty-companion.exe`; only knows the Windows zip. |
| `README.md`, `INSTALL.md` | "PC: Windows 10 or 11"; only Windows install and firewall steps. |

The pairing code and addresses are already shown in the browser studio (`crates/ui/src/app.rs` ~line 1026), so the Win32 window is a convenience, not a requirement.

## Global Constraints

- Windows behaviour and data location are unchanged. Existing Windows users must not lose scripts.
- No cloud services. New crates only if small and pure Rust; no GTK/AppKit bindings in this release.
- Linux binaries are static (`*-unknown-linux-musl`) so one tarball runs on any distro.
- macOS binary is universal (arm64 + x86_64), macOS 11 or newer.
- `--self-test` must pass on every platform in CI, on the packaged build.
- All existing tests and clippy (`-D warnings`) keep passing on Windows.

## Decisions needed before Task 6

1. **Apple notarization. Decided 2026-11-02: ad-hoc signing for v1.1.0.** Notarized builds open with a normal double-click but need an Apple Developer Program membership ($99/year) and its Developer ID certificate as CI secrets. Ad-hoc signed, users approve the app once in System Settings › Privacy & Security › **Open Anyway** (right-click › Open no longer bypasses Gatekeeper on macOS 15). INSTALL.md must walk through that step. Revisit notarization if Mac users struggle.
2. **Linux format.** **Recommendation:** tarball with an `install.sh` that copies to `~/.local` and adds a menu entry. AppImage/Flatpak can come later.
3. **Test hardware.** Task 9 needs a Mac and a Linux PC on the same Wi-Fi as the tablet. A Linux live USB on an existing PC is enough for Linux.

---

### Task 1: Platform data folder

**Files:** Modify `crates/companion/src/lib.rs` (new `pub fn data_folder()`), `crates/companion/src/main.rs` `run()`. Test: `crates/companion/tests/server.rs` or a new `tests/paths.rs`.

- [ ] Add `data_folder_from(os, env: impl Fn(&str) -> Option<OsString>) -> PathBuf` so it can be tested without touching real env:
  - Windows: `%LOCALAPPDATA%\RustyPrompter` (unchanged)
  - macOS: `$HOME/Library/Application Support/RustyPrompter`
  - Linux/other: `$XDG_DATA_HOME/rustyprompter`, else `$HOME/.local/share/rustyprompter`
  - If nothing resolves, return an error instead of `"."`.
- [ ] Tests for each branch, including empty `XDG_DATA_HOME` (treated as unset per the XDG spec).
- [ ] `run()` uses it when `--data` is absent; create the folder with `create_dir_all`.

### Task 2: Find bundled UI inside a macOS app

**Files:** Modify `crates/companion/src/main.rs` `web_folder()`.

- [ ] Check, in order: `--web`, `<exe dir>/web`, `<exe dir>/../Resources/web`. Return the first containing `index.html`, otherwise the first path (so the existing "bundled interface is missing" error still fires).
- [ ] Self-test already loads the bundled page, so packaging tests in Task 7 cover the `.app` layout.

### Task 3: Browser-first lifecycle (all platforms)

Replaces the need for a native window on macOS/Linux and fixes "already running" on Windows.

**Files:** `crates/companion/src/lib.rs`, `crates/companion/src/main.rs`, `crates/ui/src/app.rs`, `crates/companion/tests/server.rs`.

- [ ] **Reopen instead of failing.** On start, write `<data>/launch.json` with the editor launch URL (owner-only permissions: `0o600` on Unix). If binding the port fails with `AddrInUse` and `launch.json` points at a live `127.0.0.1` server, open that URL in the browser and exit 0. Delete the file on clean shutdown.
- [ ] **Quit from the studio.** Add `POST /api/quit` guarded by the existing `editor()` check (loopback + cookie + origin). It triggers a `tokio::sync::Notify` that `run()` awaits alongside Ctrl+C (and SIGTERM on Unix). Add a **Quit RustyPrompter** button to the studio's PC-side menu, with a confirm that says tablets keep their scripts.
- [ ] Tests: `/api/quit` returns 403 for a non-loopback peer and for a missing cookie; returns 200 and notifies for the editor.
- [ ] Windows keeps `window.rs`; closing the window still quits. The Quit button also works there.

### Task 4: Friendlier non-Windows startup

**Files:** `crates/companion/src/main.rs`, `crates/companion/src/lib.rs`.

- [ ] `webbrowser::open` failure becomes a printed message with the URL, not an error.
- [ ] On non-Windows, print to stdout: studio URL, tablet addresses, pairing code, "Press Ctrl+C or use Quit in the studio to stop." (Visible when started from a terminal; harmless otherwise.)
- [ ] Startup errors on macOS: also append them to `<data>/companion.log` so a Finder launch that fails leaves a trace. INSTALL.md points to it.
- [ ] Replace "RustyPrompter.exe" / "Windows ZIP" in API errors with "the RustyPrompter app" / "the download".

### Task 5: Cross-platform build scripts

**Files:** `scripts/task.py`, `scripts/bootstrap.py`, `scripts/bundle_ui.py`, `scripts/build.py`, `scripts/verify.py`, `scripts/package.py`.

- [ ] `task.py`: apply the isolated `.tools` toolchain and w64devkit settings only on Windows and only when present; elsewhere use the system `cargo` (CI installs it).
- [ ] `bootstrap.py` / `bundle_ui.py`: choose download URLs by `platform.system()`/`machine()`; use `curl` (not `curl.exe`) off Windows; strip `.exe` suffixes off Windows. In CI, prefer `cargo install wasm-bindgen-cli --version <pinned> --locked`.
- [ ] `build.py`: add `--desktop-only` and `--target <triple>`; derive the binary name (`rusty-companion` vs `.exe`); stage into `dist/RustyPrompter-<platform>/`. Leave the Android branch Windows-only for now.
- [ ] `build.py --ui-only` produces `web-dist/` so CI can build it once and pass it as an artifact.
- [ ] `verify.py` / `package.py`: verify and checksum whichever desktop archives exist; SHA256SUMS covers all of them.

### Task 6: macOS packaging

**Files:** `scripts/package_macos.py` (create), `packaging/macos/Info.plist` (create), `packaging/macos/RustyPrompter.icns` (create from the launcher icon).

- [ ] Build `aarch64-apple-darwin` and `x86_64-apple-darwin`, combine with `lipo -create`.
- [ ] Assemble `RustyPrompter.app/Contents/{MacOS/RustyPrompter, Resources/web, Resources/RustyPrompter.icns, Info.plist}`. `Info.plist`: bundle id `com.rustyprompter.companion`, `LSMinimumSystemVersion 11.0`, `LSUIElement true` (no Dock icon with nothing to show; the browser is the UI).
- [ ] Sign: `codesign --force --deep -s - RustyPrompter.app` (ad-hoc). If decision 1 is "notarize": Developer ID sign with hardened runtime, `xcrun notarytool submit --wait`, `xcrun stapler staple`.
- [ ] Zip with `ditto -c -k --keepParent` (keeps signatures and permissions). Include LICENSE, NOTICE, THIRD_PARTY_NOTICES.md, licenses/ next to the app.

### Task 7: Linux packaging

**Files:** `scripts/package_linux.py` (create), `packaging/linux/rustyprompter.desktop`, `packaging/linux/install.sh`, `packaging/linux/rustyprompter.png`.

- [ ] Build `x86_64-unknown-linux-musl` (ubuntu-24.04 + `musl-tools`) and `aarch64-unknown-linux-musl` (ubuntu-24.04-arm). Confirm `file` reports "statically linked".
- [ ] Tarball `RustyPrompter-Linux-<arch>/` with `rustyprompter`, `web/`, `install.sh`, `rustyprompter.desktop`, icon, docs and licenses.
- [ ] `install.sh`: copy to `~/.local/share/rustyprompter-app/`, symlink `~/.local/bin/rustyprompter`, install the `.desktop` file and icon; `--uninstall` removes them (never the scripts database).

### Task 8: GitHub Actions

**Files:** `.github/workflows/ci.yml`, `.github/workflows/release.yml` (create).

- [ ] `ci.yml` on push/PR: `cargo test -p rusty-core -p rusty-companion` and clippy on windows-latest, macos-14, ubuntu-24.04.
- [ ] `release.yml` on tag `v*`: job `ui` builds `web-dist` once → artifact; jobs `macos`, `linux-x86_64`, `linux-arm64` download it, package, run `--self-test` against the **packaged** binary, then `gh release upload` to the tag's release.
- [ ] Release flow: tag → CI uploads Mac/Linux → run the existing local `build.py` + `package.py` on Windows and upload Windows zip, APK and a combined `SHA256SUMS.txt`.

### Task 9: Docs and real-device validation

**Files:** `README.md`, `INSTALL.md`, `VALIDATION.md`.

- [ ] README requirements: "PC: Windows 10/11, macOS 11+, or 64-bit Linux".
- [ ] INSTALL.md sections for macOS (Open Anyway, firewall "Allow incoming connections", data at `~/Library/Application Support/RustyPrompter`, quit from the studio) and Linux (install.sh, `ufw allow from 192.168.0.0/16 to any port 8766 proto tcp`, data at `~/.local/share/rustyprompter`).
- [ ] Manual checklist in VALIDATION.md, on a real Mac and a real Linux PC with the tablet:
  - First launch opens the studio; scripts survive a restart.
  - Tablet pairs over Wi-Fi; edits sync; unpair revokes.
  - Launching a second time reopens the studio instead of erroring.
  - Quit in the studio stops the server (port 8766 free afterwards).
  - macOS: firewall prompt appears and Allow works; confirm macOS 15 Local Network privacy does not block the tablet's incoming connections.
  - Linux: works on GNOME (Wayland) and from a plain terminal over SSH (`--headless`).

## Order and size

Tasks 1–4 are one companion change (about a day) and can be tested on Windows. Task 5 is a prerequisite for 6–8. Tasks 6 and 7 are independent of each other. Task 9 needs hardware and should gate the v1.1.0 tag.

## Out of scope

- Native windows or tray icons on macOS/Linux (revisit if the browser-only flow confuses people).
- iPad or Linux-tablet readers; the reader stays Android.
- Auto-update, Homebrew cask, Flatpak, Snap.
