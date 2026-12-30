# FLighter 1.0.0 — Release notes (DRAFT)

> **Status: draft, not released.** No tag, no GitHub Release and no binary has been published with this name yet. The version bump to 1.0.0 happens only after every Pending item in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) is resolved or explicitly waived in writing by the owner.

## What is in the package

- `flighter-daemon.exe` — background engine, single device owner, named-pipe IPC, schedules, tray icon and lock/power/display handling.
- `flighter-ui.exe` — native Slint UI (7 settings tabs; keyboard and UI Automation accessible).
- `flighterctl.exe` — command-line control, diagnostics (`doctor`) and bounded hardware probes.
- Portable zip and per-user Inno Setup installer; `SHA256SUMS.txt` lists the SHA-256 for both.

## Requirements

- Windows 10 1903+ / Windows 11 x64.
- Per-user install (no administrator); the installer never enables autostart and starts no process.
- No network access, no telemetry.
- Only one lighting writer at a time: close DX Light or any other lighting application before FLighter opens the HID interface (FLighter refuses and explains while a competing app is running).

## Highlights

- Modes: screen sync (DXGI Desktop Duplication + D3D11 GPU zone sampler, automatic GDI fallback), audio (WASAPI system loopback, WASAPI microphone where a capture endpoint exists), static colour and off.
- Configurable brightness, colour calibration, layouts, schedules with real minute boundaries, lock/suspend handling and HKCU Run autostart.
- Persistent configuration with atomic writes, last-good recovery and debounce; daemon restart restores the desired state.
- Tray icon and context menu (open UI, brightness submenu 20–100%, screen/audio/static/off/quit); embedded FLighter icon in all executables.
- Screen-sync frame encoding: SC frames with five-byte section groups; hardware sweep on firmware 1.9.4 rendered 1–48 sections correctly (49 left the strip dark) — `MAX_SECTIONS` is 48, runtime default stays 32 sections at 30 fps.
- Native UI with full keyboard focus/activation (Tab, Space/Enter, arrows, Home/End) and UIA roles/patterns verified; the UI is bilingual: Simplified Chinese source plus a bundled English (en_US) translation selected in Settings → Behaviour → Interface language (follows the system language by default); daemon error/status messages are localized too.

## Verification at time of writing

See [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) for the live table. Verified so far includes: unit tests (109), fmt/clippy, mock acceptance (29 checks with UI), platform-event messages, 60 fps probe pacing, static/brightness/off on the target strip, screen sync (SC sections), WASAPI loopback audio, restart persistence, real clock schedules, autostart mechanism (HKCU Run), tray actions (including simulated TaskbarCreated re-add), UIA 35/35, keyboard-only walkthrough 16/16, real-device UI flow 17/17, real interactive lock/unlock 10/10, microphone capture on a second host, embedded-icon executables, silent installer install/upgrade/uninstall and a clean-checkout rebuild.

## Known limitations (1.0.0)

- **HDR:** HDR/high-bit-depth desktops are detected and refused with an explicit message; HDR tone mapping is not implemented (SDR only).
- **Rotated displays and letterbox/black-bar detection:** not implemented; layout zones are configured manually.
- **Microphone source:** verified on a second laptop host with a working Intel Smart Sound microphone array (WASAPI capture initialized; a 1 kHz playback tone flipped `audio_no_signal` and moved the lit LED count 0–34 on the mock device). The original development host has no usable capture endpoint for any application (WASAPI 0x8000FFFF, MME error 1); microphone coverage is therefore limited to the second host and a playback tone rather than live voice.
- **Device scope:** hardware verification targets model 000603, firmware 1.9.4, 63 LEDs. Other models, firmwares, BLE/2.4G dongles, Linux and macOS are out of scope.
- **0xF1 status frame:** FLighter does not depend on it; trigger and cadence remain unverified.
- **Installer signing:** the installer is unsigned; a SmartScreen prompt on downloaded copies is expected. Verify `SHA256SUMS.txt`.
- **Still being verified before release:** 8-hour hardware soak, real reconnect/hot-plug, real sleep/resume, next-logon autostart, latency and same-content CPU comparison with the vendor application and an open-source implementation, and real screen-reader speech.

## How to roll back to the vendor application

FLighter does not modify the DX Light installation, its configuration or its autostart entry; its own autostart is a separate HKCU Run value named `FLighter`.

1. In FLighter choose **关闭灯光** (or tray → 退出 / 关闭灯光) so the strip is released; quit from the tray menu if you want no FLighter process running.
2. Optional: disable autostart with `flighterctl autostart off` (or the in-app toggle), then uninstall FLighter from **Settings → Apps** (or run `unins000.exe`), or simply delete the portable folder. The installer removes program files, shortcuts and its uninstall key while keeping `%LOCALAPPDATA%\FLighter\config.json`; delete that folder manually if you also want to erase settings.
3. Make sure no `flighter-daemon.exe` or `flighter-ui.exe` process is running, then start **DX Light** again from its shortcut. DX Light's own configuration and Run entry are untouched.
4. Never run DX Light and FLighter as lighting writers at the same time.

## Artifact integrity

- The release page will attach the portable zip, the per-user installer and `SHA256SUMS.txt`. Inno Setup builds embed a timestamp, so verify the checksums from the same release build rather than comparing hashes across rebuilds.

