# FLighter release acceptance

Status: living document. Items marked **Done** have reproducible evidence in
this repository (unit tests, the mock acceptance script or CI). Items marked
**Pending** require either an explicit hardware test window from the owner or
additional implementation. A 1.0 tag is not created until every Pending item
is resolved or explicitly waived in writing.

## 1. Reproducible automated checks (no hardware required)

| Item | How | Status |
|---|---|---|
| Formatting, clippy (-D warnings), unit tests, release build | CI workflow `check` on windows-latest | **Done** (green on main) |
| Core logic (protocol, colour, layout, config, schedules, audio DSP) | `cargo test --workspace` (core 65 tests) | **Done** |
| Mock transport + device session | device crate tests (8) | **Done** |
| Windows layer (storage recovery, IPC pipe, conflict detection, audio analyzer, autostart command quoting, desktop format guard, frame-change helper, window smoke) | flighter-win tests (22 passed + 1 ignored desktop capture smoke) | **Done** |
| Daemon engine state machine (mode/power/brightness/colour, lock, suspend/resume, config normalization, schedule boundary and manual override) | `cargo test -p flighter-daemon` (5) | **Done** |
| End-to-end mock daemon + UI callbacks | `scripts/acceptance-mock.ps1 -WithUi` (29 checks) | **Done** |
| Windows UI Automation accessibility (out-of-process pattern driving) | `scripts/uia-accessibility-check.ps1` (35 checks: roles/names for mode buttons, sliders, tabs, colour swatches, checkboxes; Invoke/RangeValue/Toggle actions reach the daemon; UI reflects the daemon snapshot; mock device only) | **Done locally**: 35/35 on release and debug, repeated runs. Real screen-reader speech (Narrator/NVDA), keyboard-only physical walkthrough and real-device UI flow still pending |
| Desktop capture smoke on a real 4K SDR display (GDI seed + DXGI attach) | `cargo test -p flighter-win live_desktop_sampling_smoke -- --ignored` | **Done locally** (SDR only; not run in CI) |
| UI screenshots reviewed blind | `docs/UI.md` review log (rounds 1–3 completed; scores 7 → 7.5 → 8/10) | **Done (rounds 1–3)** |
| Short mock soak with mode cycling | `scripts/soak-mock.ps1 -Seconds 120` (cycles static/screen/audio/off every 6 s; samples working set, private bytes, CPU, threads, frames, runtime errors) | **Done locally**: release 120 s — 7/7 checks, no runtime errors, 283 frames, private bytes ~50 MB while screen active / ~9 MB idle / ~20 MB audio, late average growth negative; debug 20 s and 60 s pass. Short soak only; 8 h hardware soak still pending authorization. |
| Release profile end-to-end | `cargo build --workspace --release`; `scripts/acceptance-mock.ps1 -BinDir target\release -WithUi` | **Done locally**: 29/29 checks on release binaries (twice consecutively after fixing update_config retry) |
| Screen-sync follows desktop changes (mock device) | `scripts/capture-animation-check.ps1` (topmost animated WinForms probe; asserts frames and live_leds change while animating and stop when idle) | **Done locally**: 5/5 on debug and release. On this host Desktop Duplication never delivered frame events (virtual display adapter), so the adaptive GDI fallback carried the stream: after the round-5 GDI sampler optimization (reusable 128×72 COLORONCOLOR thumbnail, 50 ms active interval, 8 ms DXGI probes while in fallback): release ~7.9–8.0 fps during animation, 0 frames when idle, daemon ~60 MB working set / ~0.75–1.17 s CPU over the ~5 s check window (fallback acquire timeout now follows the next GDI poll deadline to avoid busy-spinning). DXGI frame delivery itself still needs a normal-GPU/real-hardware check. |
| Portable zip packaging | `scripts/package.ps1` | **Done locally**: FLighter-0.1.0-win64-portable.zip (8,755,565 bytes, SHA256 a432d559…50ec4) + SHA256SUMS.txt built from release binaries (gitignored `dist/`) |
| Per-user installer compilation | `packaging/flighter.iss` via Inno Setup 6 | **Pending**: ISCC not installed on the dev host; compile and install/uninstall test still required |

## 2. Hardware validation (blocked on explicit lighting authorization)

All items below require the owner's explicit low-light hardware test window.
Until then FLighter stays in mock-only operation: no HID writes, vendor app
untouched, no Task Scheduler changes.

| Item | Acceptance | Status |
|---|---|---|
| Protocol confirmation on firmware 1.9.4 | Read device info (000603, 63 LEDs), confirm SC payload encoding (per-LED RGB vs sections), enter-sync handshake, 0xF1 acknowledgement semantics, safe frame rate/section ceiling using bounded low-brightness probes | **Pending authorization** |
| Output report edge cases | Confirm real OutputReportByteLength/64-byte framing on the device (transport validates caps) | **Pending authorization** |
| Static colour / brightness / power-off | Visual match against known swatches at low brightness; off sequence leaves strip dark | **Pending authorization** |
| Screen sync | SDR: moving content reaches the strip at configured fps; static desktop holds the GDI seed; latency measured; HDR desktops are detected and refused with an explicit message (no silent wrong colour); rotated displays and black-bar letterbox detection are **not implemented** | **Pending authorization** (SDR); HDR/rotation **not implemented** |
| Audio | System loopback and microphone each start only in audio mode; silence reports 安静中; four modes and four palettes switch live; exclusive-mode/device-loss errors are honest | **Pending authorization** |
| Reconnect | Unplug/replug while active reconnects within a few seconds and reproduces the desired output | **Pending authorization** |
| Lock/unlock | With default off-when-locked the strip goes dark on lock and restores on unlock; disabling the option keeps it lit | **Pending authorization** |
| Sleep/resume | Suspend stops workers and marks output off without HID writes during suspend; resume reconnects, converges schedules once and restores output | **Pending authorization** |
| Restart persistence | Kill/restart daemon restores mode, brightness, colour, layout and schedules; corrupt config recovers last-good | **Mock verified**; real device **pending** |
| Schedules | Real minute boundary fires once; misses during sleep apply only the latest outcome; manual override survives until the next boundary | **Unit + mock verified**; real clock **pending** |
| Autostart | Toggling in UI registers/removes per-user Task Scheduler task `FLighter` (ONLOGON, delayed, LIMITED); next logon starts daemon background; no admin prompt | **Pending authorization** (never invoked without hardware/opt-in) |
| Vendor conflict & takeover | With DX Light running, live mode refuses and explains; after owner exits it, FLighter connects; backups of vendor config and HKCU Run exist; rollback steps verified | Detection **read-only verified** (doctor sees DX Light.exe); takeover **pending authorization** |
| 8-hour soak | Memory/CPU bounded, no frame queue growth, no stuck state across lock/sleep/display changes | **Pending authorization** |
| Performance comparison | Release-build memory/CPU/latency vs vendor Electron 3.7.21 and at least one open-source reference under identical content | **Pending authorization** |

## 3. Release checklist (after hardware acceptance)

- [ ] Version bumped in workspace Cargo.toml and UI About.
- [ ] `scripts/package.ps1 -Build` on a clean host produces portable zip and installer + SHA256SUMS.
- [ ] Inno Setup per-user install / uninstall / upgrade tested; no admin required; app data preserved.
- [ ] README/ROADMAP/NOTICE updated with verified HDR/rotation limitations if still absent.
- [ ] Release notes list known limitations and how to roll back to the vendor application.
- [ ] CI green on main; tag `v1.0.0`; GitHub Release with zip, installer and checksums.
- [ ] CollabCenter LOG records final evidence and residual risks.
