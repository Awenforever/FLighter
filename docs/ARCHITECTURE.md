# FLighter architecture

Status: accepted for v1, 2026-12-30; implementation notes updated for M2. See [ADR-0001](adr/0001-architecture.md) for context and alternatives and [UI.md](UI.md) for the Slint screen design.

## Implementation status (2026-12-30)

- **Implemented and unit-tested:** protocol framing/checksums/section encoder/device-info parser (`flighter-core`), mock transport and device session (`flighter-device`), config schema/atomic store/recovery, schedule evaluator, linear-light colour pipeline, audio DSP and renderers, named-pipe IPC with current-user DACL, native SetupAPI HID transport, DXGI Desktop Duplication + D3D11 compute-shader zone sampler with GDI seed/fallback, WASAPI loopback/microphone worker, HKCU Run autostart, hidden platform window for session lock and power broadcasts, daemon engine reconciler, Slint native UI and `flighterctl` (including the guarded hardware probe).
- **Hardware-verified on 2026-12-30 (model 000603, firmware 1.9.4, 63 LEDs, ≤20% brightness):** HID reports are 65 bytes (report ID 0 + 64 data bytes); `readDeviceInfo` returns 000603/63/1.9.4/UUID `(matches vendor config)`; static `0x86` sections, `0x87` brightness and `0x97`×4 + black off work; screen sync accepts **SC frames (action 0x80) with five-byte section groups** (default `SyncEncoding::Sections`) and follows desktop colours; WASAPI loopback drives audio mode and reports silence correctly; static state survives a daemon kill/restart; HKCU Run autostart toggles on/off.
- **Capture fallback (round 4, optimized round 5):** if Desktop Duplication is created but delivers no frame within 1.2 s, the capture worker enters an adaptive GDI thumbnail polling mode (50 ms interval while content changes, 500 ms when idle; emits only changed frames; 8-bit sRGB tolerance 3/255) and returns to pure DXGI as soon as a DXGI frame arrives. The fallback keeps one reusable GDI memory DC + 128×72 BGRA DIB (`GdiSampler`, freed on drop), stretches the monitor once per poll with `COLORONCOLOR` (nearest-neighbor is sufficient because each LED zone averages many thumbnail pixels in linear light), and averages zones in `samples_from_thumbnail`. While in fallback the DXGI acquire timeout is derived from the time left until the next GDI poll (clamped to 4..50 ms) so the worker neither busy-spins between polls nor delays a real DXGI frame. This makes screen sync work on hosts whose virtual/remote display adapter accepts `DuplicateOutput` but never delivers present events. `CaptureEvent::Fallback` updates `runtime.capture_backend`; `scripts/capture-animation-check.ps1` verifies change-driven frames with a topmost animated window.
- **Implemented after the first merge:** read-only vendor conflict detection (`flighter-win::conflict`, ToolHelp process-name snapshot checked before any live HID open; `flighterctl doctor`), an automated mock acceptance harness (`scripts/acceptance-mock.ps1`), tabbed Slint settings, single-threaded UI pipe polling with bounded connect retry, daemon engine unit tests, portable packaging/Inno Setup definition, HDR/高位深 desktop format rejection in the capture path (`check_desktop_format`: only 8-bit SDR BGRA8/RGBA8 are sampled; FP16 scRGB and 10-bit formats fail with an explicit message), and Slint accessibility roles/labels/actions on all custom controls, verified out-of-process by `scripts/uia-accessibility-check.ps1` (35 assertions on debug and release builds: Button/Slider/CheckBox roles and names, Invoke/RangeValue/Toggle patterns, daemon state sync).
- **Deliberately deferred:** HDR duplication formats and tone mapping, rotated displays, letterbox detection, renderer fallback other than the explicit Slint software backend, additional interface languages beyond Simplified Chinese and English, release packaging, and every real-hardware behavior check. The descriptions below are the target design; where they say "fall back" or "detect", treat that as not yet implemented unless listed above.

## Design priorities

1. Correct state over hopeful state: the UI shows what the device and capture/audio pipelines are actually doing.
2. Never queue stale frames: bounded single-slot handoff, latest frame wins.
3. No periodic work when nothing changes: capture is change-driven; static/off modes sleep on events.
4. Keep pure logic OS-free and exhaustively testable; keep Windows-specific code behind narrow traits.
5. One writer per resource: daemon owns HID, capture, audio and config; UI owns none of them.

## Processes

| Process | Responsibility | Exit behavior |
|---|---|---|
| `flighter-daemon` | Device owner, engine, scheduler, config, capture/audio coordinators, tray icon, local IPC server | Runs in user session; started at logon if enabled; explicit quit sends off command and exits |
| `flighter-ui` | Slint window, commands, live snapshot rendering | On window close the process exits; tray remains in daemon |
| `flighterctl` | Diagnostics, mock replay, controlled hardware probes and acceptance scripts | On demand |

The daemon is a normal user-session process, not a Windows service in session 0: screen capture, WASAPI and tray need the interactive session. Autostart uses the per-user HKCU Run value `FLighter` (no admin, separate from the vendor's Run entry). The tray icon is best-effort: if `Shell_NotifyIcon` fails (e.g. started before explorer's taskbar is ready at logon) a 2 s timer retries quietly until it succeeds, and the icon is re-added on explorer's `TaskbarCreated` broadcast after a shell restart. IPC clients retry briefly (up to 400 ms) while the single-client pipe is busy (`ERROR_PIPE_BUSY`), so command-line tools and the UI do not fail during client handover.

## Crates

| Crate | Layer | Notes |
|---|---|---|
| `flighter-core` | Pure | Protocol frames, capability model, Desired/Actual state machine, schedule evaluation, linear-light colour math, audio feature/mapping math, config schema and migrations |
| `flighter-device` | Transport | HID I/O behind a trait, mock fault injection, chunk writer, frame pacing, reconnect policy, device info parser |
| `flighter-win` | Windows | DXGI/D3D11 capture, WASAPI loopback/capture, power/session/display events, HKCU Run autostart, paths/logs, named pipe transport, single instance |
| `flighter-daemon` | Orchestration | Owns all mutable engine state; runs controller/reconciler loop; serializes all HID writes; serves IPC; owns tray |
| `flighter-ui` | Presentation | Slint view + view model; no hardware or OS capture code |
| `flighterctl` | Operations | Dry-run diagnostics, recorded replay, guarded low-light hardware probes |

## Engine and data flow

- **Capture thread:** owns the DXGI duplication object and D3D11 device. It waits for desktop changes, runs the downsample compute pass and publishes a compact linear-light zone sample into a triple-buffer or single-slot channel.
- **Audio thread:** owns the WASAPI client. The capture callback copies samples into a bounded ring buffer; the DSP worker produces band energies, onset/beat state, RMS and stereo features and publishes a compact frame.
- **Device writer thread:** the only HID owner. It serializes commands and streaming frames, enforces a frame budget, replaces any unsent frame with the newest one and reconnects with bounded backoff.
- **Controller/reconciler:** consumes events (user commands, schedule boundaries, device connect/disconnect, power/lock, display/audio changes), resolves the Desired State, and issues idempotent actions. It never blocks on I/O.
- **IPC thread:** serves length-prefixed versioned messages over a current-user-only named pipe. UI subscribes to at most 15 snapshots per second; screen frames themselves are never sent over IPC.

Hot paths must not allocate per frame. That property is enforced with tests using a counting allocator around the pure pipeline and capture sample conversion.

## Screen capture and colour

- Primary backend: **DXGI Desktop Duplication** with **D3D11**. Create the duplication output with SDR and HDR formats where supported, map each monitor by stable device path/LUID, and read colour-space metadata per frame.
- **GPU sampling:** a compute shader evaluates the physical LED zones (area-weighted) into a tiny readback texture. For 63 LEDs, CPU readback is about 63 linear RGBA samples, not a full screenshot.
- **HDR/SDR:** only 8-bit SDR (BGRA8/RGBA8) is sampled today; HDR/10-bit desktop formats are rejected with an explicit error (HDR tone mapping is not implemented yet).
- **Letterbox:** not implemented yet; `ignore_black_bars` is stored in config for a future implementation.
- **Colour order:** linear-light area average → time smoothing (real `dt`, zero means immediate) → black point/saturation → white balance → output encoding and power limiter. The default power limiter caps R+G+B at 255 per LED.
- **Lifecycle:** handle access loss, resolution/rotation/DPI changes, monitor add/remove, display sleep, lock screen, HDR toggle and resume. GDI is the fallback only when duplication cannot initialize; Windows Graphics Capture is not added unless a required scenario proves it necessary.
- **Hardware limits:** a small GPU→CPU pipeline budget and an explicit send budget prevent queue growth. Protected/DRM content remains black by OS design and is documented, not bypassed.

## Audio

- Sources: WASAPI loopback of a selected render endpoint, or a selected capture endpoint (microphone/line-in). Device/endpoint changes trigger reinitialization.
- DSP: 1024-point Hann FFT, hop 512, capped at 60 analysis updates per second; RMS, log-spaced bands, spectral centroid, spectral-flux onset with adaptive threshold, slow AGC, noise gate and soft limit.
- Four modes: Spectrum (mirrored or directional), Pulse (low-frequency transient envelope), Flow (tonal centroid + stereo movement), Meter (RMS + peak hold). Four calibrated palettes; sensitivity and response controls.
- Silence and failure are first-class UI states. Exclusive-mode output that yields silent loopback is reported with a concrete next step; no synthetic signal is injected.

## Device and protocol

- Protocol construction lives in `flighter-core::protocol`; payload encoding strategy is separate from transport so unverified SC encoding can be switched after hardware confirmation.
- Only HID interface 0 on vendor page `0xFF00` is opened. The keyboard-capable interface is never opened. Default builds do not send the vendor auto-URL keyboard command.
- The device state machine makes entering sync explicit, uses bounded retries and keeps the user-visible desired state separate from the reported actual state. A sync session that stops receiving confirmation or stops producing frames is detected and re-established.
- Streaming policy: default 30 fps, at most 32 colour sections in compressed mode, full per-LED stream preferred where supported. Send rate and section limit are only raised after per-device verification; firmware 1.9.4 rendered up to 48 sections in a probe sweep (49 left the strip dark), so `MAX_SECTIONS` is 48 while the runtime default stays 32.
- Reconnect and resume create a fresh device handle, re-read device info, and reapply the current desired mode. The last good frame is retained only to immediately repaint after reconnect.
- Vendor-app conflict: detect the known DX Light process path/name and refuse silent competition for the HID device; present an explicit takeover flow.

## State, persistence and schedules

- **Desired State:** power, mode, brightness, static colour, layout, calibration, selected display, selected audio endpoint/mode, schedule rules, autostart intent, lock-screen behavior, locale and UI options.
- **Actual State:** connection, firmware/capabilities, active capture backend, capture/audio health, effective mode, last frame/last applied reason, recent errors.
- The daemon is the only config writer. Files live under `%LOCALAPPDATA%\FLighter\` (device-bound, no roaming): `config.json`, `config.last-good.json`, `logs/`. Writes use a temp file, flush, atomic replace and a backup. Schema version, per-field defaults and migrations prevent one new field from resetting everything.
- Persistence never blocks the hot path. Commands update desired state in memory, schedule a debounced save, and only after successful atomic persistence is the saved revision updated.
- Schedules are pure functions of local time and weekday. On wake, FLighter applies the state implied by the current window once, without replaying missed transitions. A manual change wins until the next schedule boundary. A rule can set off/on and optionally a preset with mode and brightness.
- Lock-screen/display-sleep defaults to off and restores the previous desired state on unlock. All transitions are idempotent.

## Autostart and packaging

- Per-user HKCU Run value `FLighter` -> `"<daemon.exe>" --background`, normal privileges, single instance. No admin; the vendor's own Run value is never modified.
- Installer: per-user Inno Setup; portable zip also provided. Uninstall removes binaries and shortcuts (the explicit in-app autostart entry is removed from HKCU Run if present); config removal is a separate, explicit user choice.
- Builds are unsigned until a signing certificate is available; releases document the SmartScreen prompt. No silent auto-update in v1.

## UI

- Slint with a native window and system tray owned by the daemon. No WebView runtime.
- The first screen answers whether the light is doing what the user asked. A live `LightRail` of the actual LED cells around a monitor outline is the signature control and layout calibration surface; colour comes only from real LED output.
- A single four-stop mode rail, direct brightness control, and a secondary sliding sheet for source/layout/schedule/startup/diagnostics. No vendor-style grid of 21 icon modes.
- System fonts: Segoe UI Variable and Microsoft YaHei UI; numeric readouts use Cascadia Mono with fallbacks. Dark-first theme with high-contrast tokens; 44 px minimum targets; full keyboard focus; UI Automation names; reduced-motion support.
- Window close exits the UI process. The tray menu remains available through the daemon.

## Security and privacy

- No listening network sockets, accounts, telemetry or cloud calls in v1.
- Named pipe ACL restricted to the current user SID; strict message sizes and version checks.
- Logs redact device UUIDs and contain no capture content. Diagnostic export is a local, explicit user action.
- No admin requirement. No opening of keyboard HID interfaces. No automatic URL opening from device data.

## Performance targets (to be measured, not assumed)

| Condition | Target |
|---|---|
| Off/static daemon | near-zero CPU, private working set <= 25 MiB |
| Screen sync, 63 LEDs, 30 FPS send | average <= 0.15 logical core, private working set <= 60 MiB, zero per-frame heap growth |
| Per-frame pipeline | p95 frame-acquired → HID write-complete <= 8 ms |
| Audio-to-frame | p95 block arrival → HID write <= 30 ms |
| UI open | <= 100 MiB, fully exits on window close |
| 8-hour soak | heap growth <= 5%, no stuck mode/device state |

Numbers are acceptance targets on the reference machine; final measurements and baseline comparisons go into the release acceptance record.

## Open verification items

See docs/PROTOCOL.md "Known conflicts to resolve on hardware" and docs/ROADMAP.md. Unverified protocol behavior stays behind the device boundary and is never guessed in the UI.
