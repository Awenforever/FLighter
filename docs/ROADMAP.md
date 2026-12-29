# FLighter roadmap and delivery gates

| Milestone | Scope | Exit gate |
|---|---|---|
| M0 — Foundation | Repo, MIT license, notices, prior-art report, protocol notes, architecture, CI, six-crate workspace | CI green on Windows; docs reviewable; no hardware access |
| M1 — Core and mock | RB/SC framing, checksums, section encoder, device info parser, Desired/Actual state machine, config/migrations/atomic save, schedule evaluator, linear-light colour math, audio DSP features, mock transport with fault injection | Unit/property tests green; mock soak shows no stuck state or queue growth |
| M2 — Windows engine | DXGI/D3D11 capture with GPU zone sampling and HDR path, GDI fallback, WASAPI loopback/input, power/lock/display/audio events, per-user autostart, single instance, named-pipe IPC, tray, logs/diagnostics | Local diagnostics run with output disabled; UI/Mock tests pass; performance measured on release build |
| M3 — Native UI | Reference review, 3 composition drafts, Slint implementation, 8 states, localization, keyboard/UIA, DPI/contrast, blind review rounds | Real window screenshots; 4–6 review rounds with zero P0/P1 and mean score >= 9.0 |
| M4 — Hardware validation | Protocol confirmation on firmware 1.9.4, safe frame-rate/section sweep, sync reliability, audio modes, mode switches, reconnect/sleep/resume/lock, HDR/SDR/monitor topologies, vendor comparison, 8-hour soak | All acceptance items in the internal acceptance record pass with evidence; any unavoidable limitation is documented |
| M5 — Release | Inno Setup per-user installer, portable zip, checksums, release notes, public docs, final acceptance and rollback check | Install/uninstall on clean test host; CI green; tag and GitHub release |

## Product acceptance summary

- Screen on means a verified stream reaches the device; off means capture stops and the strip is dark.
- Restart, sleep, lock/unlock, unplug/replug and display/audio changes always reconcile to the last desired state.
- Audio reaction works for both system output and microphone, with honest silence/error states.
- Typical use stays far below Electron memory and CPU, and the UI window can be closed without stopping the light.
- No network, no telemetry, no admin requirement, no keyboard-interface activation.

See docs/ARCHITECTURE.md for the concrete performance targets and docs/PROTOCOL.md for pending hardware checks.
