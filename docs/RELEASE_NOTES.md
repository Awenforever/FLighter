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
- **Clean-host build (Valentines, separate laptop host): PASS.** Fresh GitHub clone of `82ad5c6` (1.0.1 code) on Valentines with a toolchain installed there from scratch (Rust 1.101.0 via rustup, MSVC 14.44.35207 Build Tools, Windows SDK 10.0.26100, Inno Setup 6.7.4, portable MinGit 2.52.0) → `cargo build --workspace --release` exit 0 (12 m 00 s), `scripts/package.ps1` exit 0 (ISCC 12.844 s): `FLighter-1.0.1-win64-portable.zip` 9,190,711 B SHA256 `d638aa3939e39b8ab3b8f689d342ae4a08ecdc1bd4ad039b9be2147d9aa70df2`, `FLighter-1.0.1-win64-setup.exe` 8,549,667 B SHA256 `f5ba953d2613a2396a5760b2a375d0424254d2ece0c34b4ee7a8f7f5efbc6182` (the clone predates the 1.0.1 README text update; release assets were rebuilt on Invictus from the final docs commit). Evidence in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) §2.
- **Real one-click upgrade 1.0.0 → 1.0.1 (Valentines, real session 1): PASS.** Installed the published 1.0.0 setup, opened Diagnostics, clicked `检查更新`: UI showed `发现新版本 v1.0.1（当前 v1.0.0）。`; clicking `下载并安装 v1.0.1` downloaded the installer, verified its SHA-256, ran the silent per-user update and relaunched the UI: `flighterctl --version` = `flighterctl 1.0.1`, new `flighter-ui` process in session 1 with window `FLighter`, daemon `app_version=1.0.1`; silent uninstall afterwards exit 0. (Earlier attempts hit only environment issues: GitHub API HTTP 403 rate limit via the shared proxy, and WinHTTP direct timeout; after the rate-limit reset the whole flow passed.) Evidence in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) §2.
- **Next-logon autostart / fresh-logon tray retry: NOT verified end-to-end (open).** Valentines boots to the Windows login screen (`king_` has a password unknown to the agent). A temporary auto-logon local account was used to obtain a real reboot→logon, but in that fresh profile Windows did not execute any HKCU Run entries (even a `cmd` control entry) and rejected `Shell_NotifyIconW(NIM_ADD)` with E_FAIL, so the test was inconclusive about FLighter; the temp account, profile, autologon values and tasks were cleaned up. The owner was asked to log in as `king_` for the real test and no reply arrived within 30 minutes. HKCU Run entry and command line are verified present; to close this item: install 1.0.1, `flighterctl autostart on`, reboot, log in, check daemon + tray icon. Details in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) §2.

## Known limitations (1.0.1)

- **HDR:** HDR/high-bit-depth desktops are detected and refused with an explicit message; HDR tone mapping is not implemented (SDR only).
- **Rotated displays and letterbox/black-bar detection:** not implemented; layout zones are configured manually.
- **Display-transition capture events:** when the desktop/display state changes while screen mode is active (for example during interactive use or a display reconfiguration), DXGI Desktop Duplication can be lost (`0x887A0026`); the daemon rebuilds the capture automatically and keeps screen mode, and the strip resumes. Repeated events during a one-hour window count as runtime errors in the soak controller; they are recoveries, not crashes.
- **Microphone source:** verified on a second laptop host with a working Intel Smart Sound microphone array (WASAPI capture initialized; a 1 kHz playback tone flipped `audio_no_signal` and moved the lit LED count 0–34 on the mock device). The original development host has no usable capture endpoint for any application (WASAPI 0x8000FFFF, MME error 1); microphone coverage is therefore limited to the second host and a playback tone rather than live voice.
- **Device scope:** hardware verification targets model 000603, firmware 1.9.4, 63 LEDs. Other models, firmwares, BLE/2.4G dongles, Linux and macOS are out of scope.
- **0xF1 status frame:** FLighter does not depend on it; trigger and cadence remain unverified.
- **Installer signing:** the installer is unsigned; a SmartScreen prompt on downloaded copies is expected. Verify `SHA256SUMS.txt`.
- **Next-logon autostart and fresh-logon tray timer:** HKCU Run entry, daemon command line and tray retry logic are implemented and unit/message-tested, but a real reboot → user logon could not be completed on Valentines because it boots to the password-protected `king_` login screen and a fresh temporary auto-logon account did not process any HKCU Run entries (inconclusive, cleaned up); see [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) §2.
- **Open-source reference comparison (partial):** source/license survey of 7 projects is in `docs/PRIOR_ART.md`; the GPL-3.0 `quiklight-windows` (no binary release) was built from source on Valentines (CMake 3.31.6 + MSVC 14.44 + SDK 10.0.26100, exe 1,148,928 B SHA256 `8c06115a…a46a8d82`), its ctest passed 2/2 and `--list-devices` on Invictus detected the strip interfaces. A controlled same-content on-device performance comparison against vendor DX Light/quiklight-windows was not run (would require a lighting window and writing the strip at quiklight's default brightness).
- **Clean-host rebuild:** verified on Valentines (separate host) for 1.0.1; done.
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

- `SHA256SUMS.txt` on the release lists the SHA-256 of `FLighter-1.0.1-win64-portable.zip` (9,190,449 bytes, `06bcabbc87455455b6fe0677d660d9364a6cb521e9dd361e23f900d7ba876e30`) and `FLighter-1.0.1-win64-setup.exe` (8,549,462 bytes, `963ce3072a0ccb27ddfbecee2a11772fd0cfb962e92932b4de14b501a437c57d`) from the final clean-checkout build on Invictus (main `04c7271`). A separate clean-host build on Valentines produced zip 9,190,711 B (`d638aa39…`) and setup 8,549,667 B (`f5ba953d…`) from the same source; Inno Setup builds embed a timestamp, so verify the checksums of the assets you download against the release `SHA256SUMS.txt`.
