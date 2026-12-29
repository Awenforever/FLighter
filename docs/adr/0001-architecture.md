# ADR-0001: Rust, Windows-native boundaries, and an on-demand UI process

Date: 2026-12-30
Status: Accepted

## Context

The vendor app is Electron 22 with native capture/device add-ons. It has high baseline memory, timer/queue-based capture, and state split across a renderer and several workers. Existing open-source replacements show the hardware can be driven from a small native process, but none meets the full FLighter scope under a directly reusable license and stack.

## Decision

1. Implement FLighter in Rust (edition 2024, pinned toolchain 1.100.1, MSVC x64).
2. Split pure domain logic (`flighter-core`) from HID transport (`flighter-device`), Windows platform services (`flighter-win`), orchestrating daemon, UI, and diagnostics CLI.
3. Run capture, WASAPI and tray in a normal per-user daemon. Do not use a session-0 Windows service for user-facing capture or audio.
4. Make the daemon the single writer of HID, capture, audio and config. The UI communicates only through a user-scoped local IPC pipe and exits when its window closes; the daemon keeps the tray.
5. Use DXGI Desktop Duplication + D3D11 compute sampling as the primary capture path, with GDI only as a fallback. Use WASAPI for loopback and input capture. Prefer event-driven and latest-frame-wins designs over periodic queues.
6. Ship a native Slint UI, subject to a license/attribution check before the dependency is added. No WebView.
7. Keep the repository MIT. Adapt MIT-licensed code only with notices; never copy GPL code. Vendor binaries are studied for interoperability only.
8. Treat all live-light behavior as gated: automated tests use mock devices and synthetic frames; hardware probes require explicit authorization and a low-brightness profile.

## Consequences

- More up-front Rust systems work than a web UI wrapper, but a much smaller runtime footprint and a deterministic data path.
- The daemon/UI process split means UI reloads or crashes do not interrupt lighting, and closing the window releases UI memory.
- Six crates add boundaries that must stay clean; the separation is justified by testability of pure logic and isolation of unsafe OS code.
- Slint licensing and Windows signing remain explicit release checks rather than implicit assumptions.

## Rejected alternatives

- **Tauri/WebView2:** fastest for visually rich UI, but retains a Chromium-class runtime, larger installer and higher idle memory; conflicts with the low-footprint goal.
- **Single process for daemon and UI:** simpler, but keeps UI libraries resident in the tray process and couples a UI crash to lighting control.
- **Windows service:** cannot capture the interactive desktop or WASAPI endpoints in session 0.
- **Port a GPL C++ implementation directly:** wrong language for the requested product and makes the MIT-sharing goal harder; benchmark only.
- **Keep the vendor app and wrap it:** preserves the latency, state and footprint problems FLighter exists to remove.
