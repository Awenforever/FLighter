# FLighter 1.0.0 — Release notes

> **Status: released 2027-01-01.** Tag [`v1.0.0`](https://github.com/Awenforever/FLighter/releases/tag/v1.0.0); the portable zip, per-user installer and `SHA256SUMS.txt` are attached to the [GitHub Release](https://github.com/Awenforever/FLighter/releases/tag/v1.0.0). The acceptance record is in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md).

## What is in the package

- `flighter-daemon.exe` — background engine, single device owner, named-pipe IPC, schedules, tray icon and lock/power/display handling.
- `flighter-ui.exe` — native Slint UI (7 settings tabs; keyboard and UI Automation accessible).
- `flighterctl.exe` — command-line control, diagnostics (`doctor`) and bounded hardware probes.
- Portable zip and per-user Inno Setup installer; `SHA256SUMS.txt` lists the SHA-256 for both.

## Requirements

- Windows 10 1903+ / Windows 11 x64.
- Per-user install (no administrator); the installer never enables autostart and starts no process.
- No telemetry. The only network access is the GitHub release update check (enabled by default, can be turned off with 启动时自动检查更新); disabling it leaves FLighter fully offline.
- Only one lighting writer at a time: close DX Light or any other lighting application before FLighter opens the HID interface (FLighter refuses and explains while a competing app is running).

## Highlights

- Modes: screen sync (DXGI Desktop Duplication + D3D11 GPU zone sampler, automatic GDI fallback), audio (WASAPI system loopback, WASAPI microphone where a capture endpoint exists), static colour and off.
- Configurable brightness, colour calibration, layouts, schedules with real minute boundaries, lock/suspend handling and HKCU Run autostart.
- Persistent configuration with atomic writes, last-good recovery and debounce; daemon restart restores the desired state.
- Tray icon and context menu (open UI, brightness submenu 20–100%, screen/audio/static/off/quit); embedded FLighter icon in all executables.
- Screen-sync frame encoding: SC frames with five-byte section groups; hardware sweep on firmware 1.9.4 rendered 1–48 sections correctly (49 left the strip dark) — `MAX_SECTIONS` is 48, runtime default stays 32 sections at 30 fps.
- Native UI with full keyboard focus/activation (Tab, Space/Enter, arrows, Home/End) and UIA roles/patterns verified; the UI is bilingual: Simplified Chinese source plus a bundled English (en_US) translation selected in Settings → Behaviour → Interface language (follows the system language by default); daemon error/status messages are localized too.
- First-run onboarding (language, theme, vendor-app reminder, optional logon autostart) and a light/dark theme that follows the Windows app theme by default (manual overrides available).
- GitHub release update check (automatic at startup, or manual) with one-click download + SHA-256 verification and unattended upgrade for installed copies.
- In-app uninstall guidance (installed copies can launch the uninstaller; portable copies get removal steps); the uninstaller removes FLighter's own HKCU Run value while keeping user settings.
- The UI starts the sibling background daemon automatically when launched without one, so the Start-menu shortcut works on a fresh machine.

## Verification of the 1.0.0 build

All evidence is recorded in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md). Summary:

- **Automated:** `cargo test --workspace --offline` — 120 passed, 0 failed, 2 ignored (the desktop-capture smoke and the loopback update-download test; the latter was run manually with `--ignored` and passed: download, SHA-256 verification and tampered download rejection). CI runs fmt, clippy and tests.
- **Mock/UI checks on the 1.0.0 build:** mock acceptance 26/26, mock acceptance with UI 29/29, platform-event messages 15/15, onboarding/theme/update-controls/uninstall-guidance 24/24, UI Automation 35/35, keyboard-only walkthrough 16/16; UI launched alone starts its sibling daemon on the real device (6/6 checks: inherited data directory, 000603/1.9.4 non-mock, lights stay off by default, no errors).
- **Visual:** screenshots of onboarding (system/light/dark), main window (light/dark), settings (light/dark) and diagnostics on the release build were reviewed.
- **Hardware, real target strip (000603 / firmware 1.9.4):** real-device UI+lighting flow 24/24, interactive lock/unlock 10/10, S3 sleep/resume, USB unplug/replug reconnect 9/9, audio-device-loss recovery 9/9, real clock schedules, HKCU Run autostart mechanism, tray actions, real Windows Narrator speech (owner-confirmed), static/brightness/off, screen sync (SC sections), WASAPI loopback audio, restart persistence, same-content CPU/memory comparison against the vendor app (12.3% vs 56.6% of one core; 45.5 MB vs 465 MB), and a 60 fps optical-latency comparison (FLighter same-frame, ≤16.7 ms; vendor onset median 83.3 ms). Microphone capture verified on a second host; embedded icons verified.
- **8-hour hardware soak (owner decision 2027-01-01):** two 8 h runs on the target strip are accepted together as the soak gate: **run 4** (overnight, 0.1.0 build): 8 h alive, 0 runtime errors, 476/476 valid samples screen/on/capture-active, frames 581,193, private memory +7.9 MB; three controller IPC samples timed out while a UI window was open concurrently (no real disconnect or state change). **run 5** (final 1.0.0 build): 8 h alive, 0 lock/suspend/disconnects, desired state 479/479, frames 517,214, private +5.4 MB / working set +41.5 MB (within limits); during active desktop use from 06:23 the DXGI Desktop Duplication surface was repeatedly lost (`0x887A0026`) and recovered automatically each time (59 transient events; capture-active 420/479 = 87.7%, below the 90% controller threshold; no crash, no stuck state). The owner accepted the combined health evidence on 2027-01-01.
- **Packaging:** clean-checkout build from a fresh local clone of `main` (`123190b`, 81 tracked files, clean tree) with `scripts/package.ps1 -Build` (offline Cargo, Inno Setup 6.7.3) — release build 536 s, ISCC 8.0 s; installer/nightly chain: see acceptance table for silent install/upgrade/uninstall on the host.
- **Post-release real GitHub update check (PASS, 2027-01-01):** the 1.0.0 build's Diagnostics page auto-checked the published release and showed `已是最新版本（v1.0.0）。` within 3 s; clicking `检查更新` kept the same result, daemon `last_error` empty (evidence: `.scratch/agent-0040/release-tests/postrelease-update/`).

## Known limitations (1.0.0)

- **HDR:** HDR/high-bit-depth desktops are detected and refused with an explicit message; HDR tone mapping is not implemented (SDR only).
- **Rotated displays and letterbox/black-bar detection:** not implemented; layout zones are configured manually.
- **Display-transition capture events:** when the desktop/display state changes while screen mode is active (for example during interactive use or a display reconfiguration), DXGI Desktop Duplication can be lost (`0x887A0026`); the daemon rebuilds the capture automatically and keeps screen mode, and the strip resumes. Repeated events during a one-hour window count as runtime errors in the soak controller; they are recoveries, not crashes.
- **Microphone source:** verified on a second laptop host with a working Intel Smart Sound microphone array (WASAPI capture initialized; a 1 kHz playback tone flipped `audio_no_signal` and moved the lit LED count 0–34 on the mock device). The original development host has no usable capture endpoint for any application (WASAPI 0x8000FFFF, MME error 1); microphone coverage is therefore limited to the second host and a playback tone rather than live voice.
- **Device scope:** hardware verification targets model 000603, firmware 1.9.4, 63 LEDs. Other models, firmwares, BLE/2.4G dongles, Linux and macOS are out of scope.
- **0xF1 status frame:** FLighter does not depend on it; trigger and cadence remain unverified.
- **Installer signing:** the installer is unsigned; a SmartScreen prompt on downloaded copies is expected. Verify `SHA256SUMS.txt`.
- **Next-logon autostart and fresh-logon tray timer:** the HKCU Run entry, daemon sync and tray retry logic are verified, and a real explorer restart re-adds the tray icon; actually logging on again after a reboot/logoff (which would interrupt the test session) was deferred by the owner on 2026-12-31, so the real next-logon start and the logon race retry timer remain unverified.
- **Open-source reference comparison:** not performed; the performance comparison covers FLighter against the vendor Electron application under identical content. No open-source lighting controller with comparable scope was benchmarked.
- **Clean-host rebuild:** the final artifacts were built from a fresh clean checkout on the same host; a rebuild on a second, independent machine was not completed (no MSVC/SDK and unreachable package sources on the second host).
- **Live 60 fps screen sync:** 60.0 fps pacing is verified through the bounded probe stream, and the owner saw no visual artefacts in a 12 s `target_fps=60` live screen-sync test; the live daemon delivered ~24 fps average under fast moving content on the test host.

## Owner decisions and waivers

- 2027-01-01: accepted run 4 + run 5 combined health evidence as the 8-hour hardware soak gate (as recorded in [RELEASE_ACCEPTANCE.md](RELEASE_ACCEPTANCE.md)).
- 2026-12-31: deferred real next-logon autostart / fresh-logon tray timer verification (requires a reboot/logoff that would interrupt the working session).
- 2026-12-31: vendor DX Light need not be restored after testing; FLighter leaves DX Light's installation, configuration and autostart untouched.

## How to roll back to the vendor application

FLighter does not modify the DX Light installation, its configuration or its autostart entry; its own autostart is a separate HKCU Run value named `FLighter`.

1. In FLighter choose **关闭灯光** (or tray → 退出 / 关闭灯光) so the strip is released; quit from the tray menu if you want no FLighter process running.
2. Optional: disable autostart with `flighterctl autostart off` (or the in-app toggle), then uninstall FLighter from **Settings → Apps** (or run `unins000.exe`), or simply delete the portable folder. The installer removes program files, shortcuts and its uninstall key while keeping `%LOCALAPPDATA%\FLighter\config.json`; delete that folder manually if you also want to erase settings.
3. Make sure no `flighter-daemon.exe` or `flighter-ui.exe` process is running, then start **DX Light** again from its shortcut. DX Light's own configuration and Run entry are untouched.
4. Never run DX Light and FLighter as lighting writers at the same time.

## Artifact integrity

- `SHA256SUMS.txt` on the release lists the SHA-256 of `FLighter-1.0.0-win64-portable.zip` (9,189,993 bytes, `b425c875f4fa75e6352c1d447cd96f6246a3dcec13bdddd9150fa4383417e8ae`) and `FLighter-1.0.0-win64-setup.exe` (8,549,281 bytes, `c5436a2b636165db04a15fceeb14f18b329f0911e6d8f5273eb15aefb6b96bef`) from the same clean-checkout build. Inno Setup builds embed a timestamp, so verify the checksums from the same release build rather than comparing hashes across rebuilds.
