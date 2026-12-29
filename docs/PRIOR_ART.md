# Prior art and build-versus-adopt assessment

Status: 2026-12-30. Scope: USB HID `1A86:FE07` DX-Light / Quiklight LED controllers on Windows.

## Conclusion

No single existing project investigated here combines Rust, native Windows UI, reliable Windows screen capture, system-audio reaction, state persistence, per-user autostart, and scheduling under a license suitable for direct reuse. FLighter therefore builds on the best MIT-licensed Rust protocol/device work and verified platform patterns, while writing the Windows capture, audio, state and UI layers in this repository. GPL projects are benchmarked only; no GPL source is copied.

| Project | License / stack | Relevant strengths | Gaps for FLighter | Decision |
|---|---|---|---|---|
| [antonbru/quiklight-macos](https://github.com/antonbru/quiklight-macos) | MIT / Rust | Independent RB/SC protocol documentation, HID interface-0 discovery, device-info parsing, sleep/wake and reconnect logic, unit-tested packet vectors | macOS-only capture; no Windows capture, audio reaction, persistence, autostart or scheduling | Primary protocol/device foundation; preserve copyright and commit provenance when code is adapted |
| [halder-sajal/rust-light](https://github.com/halder-sajal/rust-light) | MIT / Rust + Slint | Windows capture behind a trait, latest-frame-wins channel, Slint UI, LED layout/config patterns, installer and CI | WLED output only; no HID device, audio reaction, schedules or state machine | Reuse architecture and selected MIT patterns; replace output and expand engine |
| [levyndot/dx-light-java](https://github.com/levyndot/dx-light-java) | MIT / Java | Windows DXGI thumbnail capture, config/autostart, power limiting, documented send-rate and segment limits | JVM application, no native product UI or audio reaction, hardware limits reported for another LED count | Behavioral reference for capture and device-safety thresholds |
| [DanielEckert-hsrt/LightControl](https://github.com/DanielEckert-hsrt/LightControl) | MIT / Python | Firmware 1.9.4 observations, WASAPI loopback music reaction, >32-section compression, profiles, keyboard-interface safety note | Python/WebView2; no Rust native engine or low-latency DXGI path | Behavioral reference for audio and section compression |
| [Furkan-x1/quiklight-windows](https://github.com/Furkan-x1/quiklight-windows) | GPL-3.0 / C++ | Native single executable, GPU downscale, black-bar detection, reconnect, tray/window unload, autostart | Not Rust; no documented PC-audio reaction; GPL prevents copying into this MIT codebase | Benchmark candidate and behavior reference only; no code reuse |
| [awawa-dev/HyperHDR](https://github.com/awawa-dev/HyperHDR) | MIT / C++ | Mature capture/audio architecture; issue #1470 provides additional DX-Light protocol observations | No native DX-Light driver in the inspected issue; large external stack | Architecture reference; no dependency planned |
| Kevinsillo/quiklight-x11 and forks | README claims MIT, but no license file was present in the evaluated tree | Linux X11 Rust implementation, layout/fps ideas | Linux-only; cross-platform fork lacks certified Windows hardware path and has an open white-flash report | Not used as a code base |

## What must be benchmarked on real hardware

Before replacing the vendor app, the following candidates will be compared on the same machine and display: vendor DX Light 3.7.21, the portable C++ `quiklight-windows` build (if a release is available), and FLighter. Measurements: idle and screen-sync CPU/memory, UI-exit footprint, capture-to-HID latency, glitches during mode switches, reconnect/sleep behavior. Results will be recorded in the internal acceptance report; public docs will contain only user-relevant verified conclusions.

## Sources checked

- Project READMEs, license files and trees retrieved from GitHub on 2026-12-30.
- quiklight-macos `docs/PROTOCOL.md` v1.3 (2026-12-16), `docs/ARCHITECTURE.md`, `docs/DECISIONS.md`.
- HyperHDR issue #1470 and comments (read 2026-12-30).
- Local static inspection of the installed vendor bundle and logs; see docs/REVERSE_ENGINEERING.md.
