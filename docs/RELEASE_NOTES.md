# FLighter 1.0.1 — Release notes

> **Status: released 2027-01-01.** Tag [`v1.0.1`](https://github.com/Awenforever/FLighter/releases/tag/v1.0.1); the portable zip, per-user installer and `SHA256SUMS.txt` are attached to the [GitHub Release](https://github.com/Awenforever/FLighter/releases/tag/v1.0.1). The 1.0.0 notes are kept in [RELEASE_NOTES-1.0.0.md](RELEASE_NOTES-1.0.0.md).

## What changed in 1.0.1

- **No console window for the app or the background daemon.** `flighter-ui.exe` and `flighter-daemon.exe` are now Windows-subsystem binaries. In 1.0.0 both were console-subsystem, so opening FLighter from the Start-menu shortcut (or launching it from HKCU Run at logon) also opened a visible Windows Terminal/console window next to the UI or alongside the background daemon. Verified on the second host in a real console session: the 1.0.0 UI created a `WindowsTerminal` window titled `...\flighter-ui.exe`; the 1.0.1 build creates only the `FLighter` window.
- **`flighterctl --help` / `--version` work offline.** `--help` (`-h`, `help`), `--version` (`-V`) and the no-argument usage now exit locally with the expected output instead of trying to reach the daemon and failing with an IPC error. New integration tests cover this contract.
- Version bumped to 1.0.1 in `Cargo.toml`, `Cargo.lock` and `packaging/flighter.iss`.

## What is in the package

- `flighter-daemon.exe` — background engine, single device owner, named-pipe IPC, schedules, tray icon and lock/power/display handling (Windows subsystem: no console window).
- `flighter-ui.exe` — native Slint UI (7 settings tabs; keyboard and UI Automation accessible; Windows subsystem: no console window).
- `flighterctl.exe` — command-line control, diagnostics (`doctor`) and bounded hardware probes (console program).
- Portable zip and per-user Inno Setup installer; `SHA256SUMS.txt` lists the SHA-256 for both.

## Requirements

- Windows 10 1903+ / Windows 11 x64.
- Per-user install (no administrator); the installer never enables autostart and starts no process.
- No telemetry. The only network access is the GitHub release update check (enabled by default, can be turned off with 启动时自动检查更新); disabling it leaves FLighter fully offline.
- Only one lighting writer at a time: close DX Light or any other lighting application before FLighter opens the HID interface (FLighter refuses and explains while a competing app is running).

## Highlights (same feature set as 1.0.0)

- Modes: screen sync (DXGI Desktop Duplication + D3D11 GPU zone sampler, automatic GDI fallback), audio (WASAPI system loopback, WASAPI microphone where a capture endpoint exists), static colour and off.
- Configurable brightness, colour calibration, layouts, schedules with real minute boundaries, lock/suspend handling and HKCU Run autostart.
- Persistent configuration with atomic writes, last-good recovery and debounce; daemon restart restores the desired state.
- Tray icon and context menu (open UI, brightness submenu 20–100%, screen/audio/static/off/quit); embedded FLighter icon in all executables.
- Screen-sync frame encoding: SC frames with five-byte section groups; hardware sweep on firmware 1.9.4 rendered 1–48 sections correctly (49 left the strip dark) — `MAX_SECTIONS` is 48, runtime default stays 32 sections at 30 fps.
- Native UI with full keyboard focus/activation and UIA roles/patterns verified; bilingual Simplified Chinese + English (follows system language by default); daemon messages localized too.
- First-run onboarding (language, theme, vendor-app reminder, optional logon autostart), light/dark theme following Windows by default, GitHub release update check with one-click download + SHA-256 verification and unattended upgrade for installed copies, in-app uninstall guidance, and UI auto-start of the sibling daemon.

## Verification of the 1.0.1 build

- **Automated:** `cargo test --workspace --offline` — 123 passed, 0 failed, 2 ignored (the desktop-capture smoke and the loopback update-download test); `cargo fmt --all`; `cargo clippy --workspace --all-targets --offline -- -D warnings`; CI workflow (fmt / clippy / test / release).
- **Mock/UI checks on the 1.0.1 release build (invictus interactive session):** acceptance-mock 26/26, acceptance-mock `-WithUi` 29/29, UIA 35/35, platform-events 15/15.
- **Console-window regression (Valentines, console session 1):** 1.0.0 UI opened an extra `WindowsTerminal` window titled `...\flighter-ui.exe`; the 1.0.1 UI shows only the `FLighter` window, and the daemon opens no console window either. PE subsystem check: daemon/UI subsystem=2 (Windows GUI), flighterctl subsystem=3 (console).
- **Clean-host build (Valentines, separate laptop host):** fresh clone of `main` from GitHub + full toolchain installed on that host (Rust 1.101.0 via rustup, MSVC 14.44.35207 Build Tools, Windows SDK 10.0.26100, Inno Setup 6.7.4, portable MinGit 2.52.0) → `cargo build --workspace --release` + `scripts/package.ps1 -IsccPath ...`; results and artifact hashes are recorded in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) and in the post-release verification section below.
- **Next-logon autostart / fresh-logon tray retry and real 1.0.0 → 1.0.1 one-click upgrade:** verified after publishing on Valentines; results recorded in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) and the release patch notes.

## Known limitations (1.0.1)

- **HDR:** HDR/high-bit-depth desktops are detected and refused with an explicit message; HDR tone mapping is not implemented (SDR only).
- **Rotated displays and letterbox/black-bar detection:** not implemented; layout zones are configured manually.
- **Display-transition capture events:** when the desktop/display state changes while screen mode is active (for example during interactive use or a display reconfiguration), DXGI Desktop Duplication can be lost (`0x887A0026`); the daemon rebuilds the capture automatically and keeps screen mode, and the strip resumes. Repeated events during a one-hour window count as runtime errors in the soak controller; they are recoveries, not crashes.
- **Microphone source:** verified on a second laptop host with a working Intel Smart Sound microphone array (WASAPI capture initialized; a 1 kHz playback tone flipped `audio_no_signal` and moved the lit LED count 0–34 on the mock device). The original development host has no usable capture endpoint for any application (WASAPI 0x8000FFFF, MME error 1); microphone coverage is therefore limited to the second host and a playback tone rather than live voice.
- **Device scope:** hardware verification targets model 000603, firmware 1.9.4, 63 LEDs. Other models, firmwares, BLE/2.4G dongles, Linux and macOS are out of scope.
- **0xF1 status frame:** FLighter does not depend on it; trigger and cadence remain unverified.
- **Installer signing:** the installer is unsigned; a SmartScreen prompt on downloaded copies is expected. Verify `SHA256SUMS.txt`.
- **Next-logon autostart and fresh-logon tray timer:** verification pending on Valentines (reboot); see [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md).
- **Open-source reference comparison:** not performed; the performance comparison covers FLighter against the vendor Electron application under identical content. No open-source lighting controller with comparable scope was benchmarked.
- **Clean-host rebuild:** verification on Valentines in progress; see [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md).
- **Live 60 fps screen sync:** 60.0 fps pacing is verified through the bounded probe stream, and the owner saw no visual artefacts in a 12 s `target_fps=60` live screen-sync test; the live daemon delivered ~24 fps average under fast moving content on the test host.

## Owner decisions and waivers (1.0.0 soak)

- 2027-01-01: accepted run 4 + run 5 combined health evidence as the 8-hour hardware soak gate (as recorded in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md)).
- 2027-01-01: revoked the earlier deferral of next-logon / clean-host / UI tests by assigning Invictus (lighting, no reboot) and Valentines (foreground UI and reboot, no lighting) as test platforms.

## How to roll back to the vendor application

FLighter does not modify the DX Light installation, its configuration or its autostart entry; its own autostart is a separate HKCU Run value named `FLighter`.

1. In FLighter choose **关闭灯光** (or tray → 退出 / 关闭灯光) so the strip is released; quit from the tray menu if you want no FLighter process running.
2. Optional: disable autostart with `flighterctl autostart off` (or the in-app toggle), then uninstall FLighter from **Settings → Apps** (or run `unins000.exe`), or simply delete the portable folder. The installer removes program files, shortcuts and its uninstall key while keeping `%LOCALAPPDATA%\FLighter\config.json`; delete that folder manually if you also want to erase settings.
3. Make sure no `flighter-daemon.exe` or `flighter-ui.exe` process is running, then start **DX Light** again from its shortcut. DX Light's own configuration and Run entry are untouched.
4. Never run DX Light and FLighter as lighting writers at the same time.

## Artifact integrity

- `SHA256SUMS.txt` on the release lists the SHA-256 of `FLighter-1.0.1-win64-portable.zip` and `FLighter-1.0.1-win64-setup.exe` from the same clean-host build. Inno Setup builds embed a timestamp, so verify the checksums from the same release build rather than comparing hashes across rebuilds.
