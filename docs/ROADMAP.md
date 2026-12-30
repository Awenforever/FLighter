# FLighter roadmap and delivery gates

| Milestone | Scope | Exit gate |
|---|---|---|
| M0 — Foundation | Repo, MIT license, notices, prior-art report, protocol notes, architecture, CI, six-crate workspace | CI green on Windows; docs reviewable; no hardware access |
| M1 — Core and mock | RB/SC framing, checksums, section encoder, device info parser, Desired/Actual state machine, config/migrations/atomic save, schedule evaluator, linear-light colour math, audio DSP features, mock transport with fault injection | **Done (merged, CI green)**: 66 core tests + 8 device mock tests |
| M2 — Windows engine | DXGI/D3D11 capture with GPU zone sampling and HDR path, GDI fallback, WASAPI loopback/input, power/lock/display/audio events, per-user autostart, single instance, named-pipe IPC, tray, logs/diagnostics | **Engine implemented, HDR/rotation pending**: SDR DXGI + GPU zones + GDI seed/fallback, WASAPI source/silence handling, native HID transport, IPC, single instance, engine reconciler and schedules; mock end-to-end passes; tray verified in an interactive session; lock/unlock/suspend/resume message handling verified on the mock platform window (`scripts/platform-events-check.ps1`); real interactive lock/unlock verified on hardware (10/10), SDR DXGI GPU-zone capture verified on hardware; real sleep/resume and real-device performance comparison still pending |
| M3 — Native UI | Reference review, 3 composition drafts, Slint implementation, 8 states, localization, keyboard/UIA, DPI/contrast, blind review rounds | **Implemented, review in progress**: reference notes, three drafts and docs/UI.md done; 5 real-window screenshots; scripted callback self-test passes; keyboard-only walkthrough 16/16, UIA 35/35 and real-device UI flow 17/17 verified; bilingual zh-CN/en_US strings implemented (language selector, English UI smoke test 22/22); blind review pending |
| Packaging (prepared) | `scripts/package.ps1` + `packaging/flighter.iss` + `assets/flighter.ico` for per-user installer and portable zip | Portable zip and per-user installer (8.4 MB) compiled locally with Inno Setup 6.7.3; silent install/upgrade/uninstall tested; tag and GitHub release still pending |
| M4 — Hardware validation | Protocol confirmation on firmware 1.9.4, safe frame-rate/section sweep, sync reliability, audio modes, mode switches, reconnect/sleep/resume/lock, HDR/SDR/monitor topologies, vendor comparison, 8-hour soak | All acceptance items in the internal acceptance record pass with evidence; any unavoidable limitation is documented |
| M5 — Release | Inno Setup per-user installer, portable zip, checksums, release notes, public docs, final acceptance and rollback check | Install/uninstall on clean test host; CI green; tag and GitHub release |

## Product acceptance summary

- Screen on means a verified stream reaches the device; off means capture stops and the strip is dark.
- Restart, sleep, lock/unlock, unplug/replug and display/audio changes always reconcile to the last desired state.
- Audio reaction works for both system output and microphone, with honest silence/error states.
- Typical use stays far below Electron memory and CPU, and the UI window can be closed without stopping the light.
- No network, no telemetry, no admin requirement, no keyboard-interface activation.

See docs/ARCHITECTURE.md for the concrete performance targets and docs/PROTOCOL.md for pending hardware checks.
