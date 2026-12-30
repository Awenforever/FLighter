# FLighter release acceptance

Status: living document. Items marked **Done** have reproducible evidence in
this repository (unit tests, the mock acceptance script or CI). Items marked
**Pending** require either an explicit hardware test window from the owner or
additional implementation. The owner granted lighting-test authorization on
2026-12-30; hardware validation started that day at ≤20% brightness with the
vendor DX Light application closed after backing up its config and HKCU Run key.
A 1.0 tag is not created until every Pending item is resolved or explicitly
waived in writing.

## 1. Reproducible automated checks (no hardware required)

| Item | How | Status |
|---|---|---|
| Formatting, clippy (-D warnings), unit tests, release build | CI workflow `check` on windows-latest | **Done** (green on main) |
| Core logic (protocol, colour, layout, config, schedules, audio DSP) | `cargo test --workspace` (core 66 tests, including the observed 1.9.4 readDeviceInfo response) | **Done** |
| Mock transport + device session | device crate tests (8) | **Done** |
| Windows layer (storage recovery, IPC pipe with busy-retry connect, conflict detection, audio analyzer, HKCU Run autostart helpers, tray retry/TaskbarCreated handling, desktop format guard, frame-change helper, window smoke) | flighter-win tests (24 passed + 1 ignored desktop capture smoke) | **Done** |
| Hardware probe / autostart CLI helpers | `cargo test -p flighterctl` (4 tests: brightness cap, RB/SC stream layout, status-report parsing) | **Done** |
| Daemon engine state machine (mode/power/brightness/colour, lock, suspend/resume, config normalization, schedule boundary and manual override) | `cargo test -p flighter-daemon` (5) | **Done** |
| End-to-end mock daemon + UI callbacks | `scripts/acceptance-mock.ps1 -WithUi` (29 checks); non-UI mode (26 checks) passes 4/4 consecutive release runs after polling the on-disk config instead of a fixed 700 ms sleep (two fsyncs per save can exceed 700 ms on a slow disk) | **Done** |
| Windows UI Automation accessibility (out-of-process pattern driving) | `scripts/uia-accessibility-check.ps1` (35 checks: roles/names for mode buttons, sliders, tabs, colour swatches, checkboxes; Invoke/RangeValue/Toggle actions reach the daemon; UI reflects the daemon snapshot; mock device only) | **Done locally**: 35/35 on release and debug, repeated runs. Real screen-reader speech (Narrator/NVDA), keyboard-only physical walkthrough and real-device UI flow still pending |
| Desktop capture smoke on a real 4K SDR display (GDI seed + DXGI attach) | `cargo test -p flighter-win live_desktop_sampling_smoke -- --ignored` | **Done locally** (SDR only; not run in CI) |
| UI screenshots reviewed blind | `docs/UI.md` review log (rounds 1–3 completed; scores 7 → 7.5 → 8/10) | **Done (rounds 1–3)** |
| Short mock soak with mode cycling | `scripts/soak-mock.ps1 -Seconds 120` (cycles static/screen/audio/off every 6 s; samples working set, private bytes, CPU, threads, frames, runtime errors) | **Done locally**: release 120 s — 7/7 checks, no runtime errors, 283 frames, private bytes ~50 MB while screen active / ~9 MB idle / ~20 MB audio, late average growth negative; debug 20 s and 60 s pass. Short soak only; 8 h hardware soak still pending authorization. |
| Release profile end-to-end | `cargo build --workspace --release`; `scripts/acceptance-mock.ps1 -BinDir target\release -WithUi` | **Done locally**: 29/29 checks on release binaries (twice consecutively after fixing update_config retry) |
| Screen-sync follows desktop changes (mock device) | `scripts/capture-animation-check.ps1` (topmost animated WinForms probe; asserts frames and live_leds change while animating and stop when idle) | **Done locally**: 5/5 on debug and release. On this host Desktop Duplication never delivered frame events (virtual display adapter), so the adaptive GDI fallback carried the stream: after the round-5 GDI sampler optimization (reusable 128×72 COLORONCOLOR thumbnail, 50 ms active interval, 8 ms DXGI probes while in fallback): release ~7.9–8.0 fps during animation, 0 frames when idle, daemon ~60 MB working set / ~0.75–1.17 s CPU over the ~5 s check window (fallback acquire timeout now follows the next GDI poll deadline to avoid busy-spinning). DXGI frame delivery itself still needs a normal-GPU/real-hardware check. |
| Portable zip packaging | `scripts/package.ps1` | **Done locally**: FLighter-0.1.0-win64-portable.zip (8,755,565 bytes, SHA256 a432d559…50ec4) + SHA256SUMS.txt built from release binaries (gitignored `dist/`) |
| Per-user installer compilation | `packaging/flighter.iss` via Inno Setup 6 | **Pending**: ISCC not installed on the dev host; compile and install/uninstall test still required |

## 2. Hardware validation (authorized 2026-12-30; ongoing)

Target device: model 000603, firmware 1.9.4, 63 LEDs, UUID (matches vendor config).
Hardware evidence is kept in the private project workspace (raw HID exchanges
and phone-camera screenshots); public notes record only the conclusions.

| Item | Acceptance | Status |
|---|---|---|
| Protocol confirmation on firmware 1.9.4 | Read device info (000603, 63 LEDs), confirm SC payload encoding (per-LED RGB vs sections), enter-sync handshake (`0x0D`), `0xF1` status semantics, safe frame rate/section ceiling | **Mostly verified**: `readDeviceInfo` returns 000603/63/1.9.4/UUID (matches vendor config); screen sync accepts **SC frames action 0x80 with five-byte section groups** (per-LED-RGB and RB-prefixed variants rejected); no `0x0D` handshake needed; 15 fps probe and 30 fps live stream worked. Still pending: explicit max-section sweep and `0xF1` status cadence (no unsolicited input reports were observed during streaming). |
| Output report edge cases | Confirm real OutputReportByteLength/framing on the device | **Verified**: InputReportByteLength=OutputReportByteLength=65; each report is report ID 0 + up to 64 frame bytes. Transport/tests updated from the earlier 64-byte assumption; WriteFile now succeeds. |
| Static colour / brightness / power-off | Visual match against known swatches at low brightness; off sequence leaves strip dark | **Verified (visual, phone camera)**: static red/green/orange at 5–20%, 0x87 brightness, 0x97×4 + black sections leave the strip dark; daemon static mode and restart restore verified. |
| Screen sync | SDR: moving content reaches the strip at configured fps; static desktop holds the GDI seed; latency measured; HDR desktops are detected and refused with an explicit message (no silent wrong colour); rotated displays and black-bar letterbox detection are **not implemented** | **SDR basic path verified on hardware**: live daemon in screen mode followed full-screen red→green changes (phone camera evidence, frames_sent increasing, no runtime errors). Latency/fps comparison, multi-monitor/rotation, HDR **not implemented** (HDR formats rejected explicitly). |
| Audio | System loopback and microphone each start only in audio mode; silence reports 安静中; four modes and four palettes switch live; exclusive-mode/device-loss errors are honest | **Loopback verified on hardware**: WASAPI loopback opened on the Realtek render endpoint; `audio_no_signal=true` during silence, `false` during a sweep tone with changing live_leds and visible spectrum segment on the strip; returns to `true` after playback. **Microphone blocked by the test host**: every capture endpoint fails `IAudioClient::Initialize` with 0x8000FFFF under Low and Medium integrity and interactive task launch; legacy MME `waveInOpen(WAVE_MAPPER)` returns 1 and DirectShow exposes no capture pin, so capture is unavailable to any app on this machine — needs a host with a working capture endpoint. Other modes/palettes and device-loss cases still pending. |
| Reconnect | Unplug/replug while active reconnects within a few seconds and reproduces the desired output | **Pending test** (not yet exercised) |
| Lock/unlock | With default off-when-locked the strip goes dark on lock and restores on unlock; disabling the option keeps it lit | **Pending test** (not yet exercised) |
| Sleep/resume | Suspend stops workers and marks output off without HID writes during suspend; resume reconnects, converges schedules once and restores output | **Pending test** (not yet exercised) |
| Restart persistence | Kill/restart daemon restores mode, brightness, colour, layout and schedules; corrupt config recovers last-good | **Verified on hardware**: after setting static #FF6A3D at 20% and force-killing the daemon, a restart with the same data dir reconnected and re-lit the strip with the same state; layout/schedule restore and corrupt-config recovery remain unit+mock verified. |
| Schedules | Real minute boundary fires once; misses during sleep apply only the latest outcome; manual override survives until the next boundary | **Verified on hardware clock**: two rules (on=static 15% at 14:28, off at 14:30) fired at the real minute boundaries — state changed `off -> static/power=true/brightness=15/frames=1` then `power=false/actual=off`, with `active_schedule_rule` and `next_schedule_minutes` updating correctly. Sleep/missed-boundary and manual-override behaviour remain unit+mock verified. |
| Autostart | Toggling in UI registers/removes a per-user logon entry; next logon starts daemon background; no admin prompt | **Mechanism verified**: HKCU Run value `FLighter` (`"<daemon.exe>" --background`) is created and removed by `flighterctl autostart on/off` and daemon sync; vendor Run value untouched. Actual next-logon start still to be confirmed after a reboot. (Task Scheduler/schtasks proved unreliable in this environment, so the implementation moved to HKCU Run.) |
| Vendor conflict & takeover | With DX Light running, live mode refuses and explains; after owner exits it, FLighter connects; backups of vendor config and HKCU Run exist; rollback steps verified | **Verified**: detection (doctor) and live refusal while DX Light.exe runs (`灯带未连接: 检测到厂商灯控应用正在运行（DX Light.exe）…`, no HID opened) confirmed; after backup + exiting vendor, FLighter connected and controlled the strip; vendor config unchanged after restart; vendor Run value untouched. |
| Tray icon and tray actions (interactive session) | Tray icon is created and clicking it opens the UI; context menu actions work | **Partially verified**: in a normal interactive session (scheduled task with interactive token, user-directory binary) `Shell_NotifyIconW(NIM_ADD)` succeeds (no `tray icon unavailable` notice) and a posted `WM_TRAY` left-click opens `flighter-ui.exe` (window `FLighter`). Right-click menu / brightness submenu / Quit via tray still pending. Earlier failures were specific to the headless automation context. |
| 8-hour soak | Memory/CPU bounded, no frame queue growth, no stuck state across lock/sleep/display changes | **Pending** (not yet run; short 120 s mock soak passed) |
| Performance comparison | Release-build memory/CPU/latency vs vendor Electron 3.7.21 and at least one open-source reference under identical content | **Partial**: working set on the test host — FLighter daemon off 18.8 MB (private 3.2 MB, 0 CPU/5 s), static 18.9 MB, screen sync with animated desktop 70.6 MB (private 50.2 MB, ~0.12 CPU core), loopback audio 26.5 MB; daemon + Slint UI ≈ 60 MB total. Vendor DX Light 3.7.21 idle: ~389–400 MB across 5 Electron processes, ~0.2 % of one core over 10 s. Latency, CPU under identical content and an open-source reference comparison are still pending. |

## 3. Release checklist (after hardware acceptance)

- [ ] Version bumped in workspace Cargo.toml and UI About.
- [ ] `scripts/package.ps1 -Build` on a clean host produces portable zip and installer + SHA256SUMS.
- [ ] Inno Setup per-user install / uninstall / upgrade tested; no admin required; app data preserved.
- [ ] README/ROADMAP/NOTICE updated with verified HDR/rotation limitations if still absent.
- [ ] Release notes list known limitations and how to roll back to the vendor application.
- [ ] CI green on main; tag `v1.0.0`; GitHub Release with zip, installer and checksums.
- [ ] CollabCenter LOG records final evidence and residual risks.
