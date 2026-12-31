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

- First-run onboarding (language, theme, vendor-app reminder, optional logon autostart) and a light/dark theme that follows the Windows app theme by default (manual overrides available).
- GitHub release update check (automatic at startup, or manual) with one-click download + SHA-256 verification and unattended upgrade for installed copies; the only network access FLighter makes and it can be disabled with 启动时自动检查更新.
- In-app uninstall guidance (installed copies can launch the uninstaller; portable copies get removal steps); the uninstaller removes FLighter's own HKCU Run value while keeping user settings.
- The UI starts the sibling background daemon automatically when launched without one, so the Start-menu shortcut works on a fresh machine.

## Verification at time of writing

See [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) for the live table. Verified so far includes: unit tests (111 passing, 1 ignored desktop-capture smoke), fmt/clippy, mock acceptance (29 checks with UI), platform-event messages, 60 fps probe pacing, static/brightness/off on the target strip, screen sync (SC sections), WASAPI loopback audio (four modes × four palettes), restart persistence, real clock schedules, autostart mechanism (HKCU Run), tray actions (including simulated TaskbarCreated re-add and a real explorer.exe restart), UIA 35/35 and keyboard-only walkthrough 16/16 (re-verified with the current release build), real Windows Narrator speech (owner-confirmed), real-device UI+lighting flow 24/24 (bilingual runtime switch, dynamic About version), real interactive lock/unlock 10/10, real S3 sleep/resume, real USB unplug/replug reconnect 9/9, audio device-loss recovery 9/9, same-content 30 s CPU/memory comparison with the vendor app (12.3% vs 56.6% of one core; 45.5 MB vs 465 MB) and a 60 fps webcam optical-latency comparison (FLighter same-frame, ≤16.7 ms; vendor onset median 83.3 ms), microphone capture on a second host, embedded-icon executables, silent installer install/upgrade/uninstall and a clean-checkout rebuild. The 8 h hardware soak completed (run 4: full 8 h, 0 runtime errors, 100% screen capture in all valid samples, bounded memory; three controller IPC samples timed out while a UI window was open concurrently), and a clean confirmation soak on the final 1.0.0 build is underway.

## Known limitations (1.0.0)

- **HDR:** HDR/high-bit-depth desktops are detected and refused with an explicit message; HDR tone mapping is not implemented (SDR only).
- **Rotated displays and letterbox/black-bar detection:** not implemented; layout zones are configured manually.
- **Microphone source:** verified on a second laptop host with a working Intel Smart Sound microphone array (WASAPI capture initialized; a 1 kHz playback tone flipped `audio_no_signal` and moved the lit LED count 0–34 on the mock device). The original development host has no usable capture endpoint for any application (WASAPI 0x8000FFFF, MME error 1); microphone coverage is therefore limited to the second host and a playback tone rather than live voice.
- **Device scope:** hardware verification targets model 000603, firmware 1.9.4, 63 LEDs. Other models, firmwares, BLE/2.4G dongles, Linux and macOS are out of scope.
- **0xF1 status frame:** FLighter does not depend on it; trigger and cadence remain unverified.
- **Installer signing:** the installer is unsigned; a SmartScreen prompt on downloaded copies is expected. Verify `SHA256SUMS.txt`.
- **Next-logon autostart and fresh-logon tray timer:** the HKCU Run entry, daemon sync and tray retry logic are verified, and a real explorer restart re-adds the tray icon; actually logging on again after a reboot/logoff (which would interrupt the test session) was deferred by the owner on 2026-12-31, so the real next-logon start and the logon race retry timer remain unverified.
- **Open-source reference comparison:** not performed; the performance comparison covers FLighter against the vendor Electron application under identical content. No open-source lighting controller with comparable scope was benchmarked.
- **Live 60 fps screen sync:** 60.0 fps pacing is verified through the bounded probe stream, and the owner saw no visual artefacts in a 12 s `target_fps=60` live screen-sync test; the live daemon delivered ~24 fps average under fast moving content on the test host.
- **8-hour hardware soak:** results of run 4 (started 2026-12-31 18:39) are inserted into [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md) when the run completes.

## How to roll back to the vendor application

FLighter does not modify the DX Light installation, its configuration or its autostart entry; its own autostart is a separate HKCU Run value named `FLighter`.

1. In FLighter choose **关闭灯光** (or tray → 退出 / 关闭灯光) so the strip is released; quit from the tray menu if you want no FLighter process running.
2. Optional: disable autostart with `flighterctl autostart off` (or the in-app toggle), then uninstall FLighter from **Settings → Apps** (or run `unins000.exe`), or simply delete the portable folder. The installer removes program files, shortcuts and its uninstall key while keeping `%LOCALAPPDATA%\FLighter\config.json`; delete that folder manually if you also want to erase settings.
3. Make sure no `flighter-daemon.exe` or `flighter-ui.exe` process is running, then start **DX Light** again from its shortcut. DX Light's own configuration and Run entry are untouched.
4. Never run DX Light and FLighter as lighting writers at the same time.

## Artifact integrity

- The release page will attach the portable zip, the per-user installer and `SHA256SUMS.txt`. Inno Setup builds embed a timestamp, so verify the checksums from the same release build rather than comparing hashes across rebuilds.

