# Interoperability notes: DX Light 3.7.21 (Electron)

> Scope: interoperability and reliability research for FLighter. This document summarizes independent observations and hypotheses. It does not contain vendor source code or bundled assets.

## Observed shipped layout

- Application: `DX Light` 3.7.21, Electron 22 runtime packaged as a Windows NSIS application.
- Runtime shape: five Electron processes under the vendor app, with `resources/app.asar` (about 26.9 MB) and native modules including `node-hid`, `serialport`, `usb`, and `@warren-robobloq/quiklight`.
- ASAR `package.json`: package name `quiklight-desktop`, version `3.7.21`, main `.webpack/main`. Bundles: `.webpack/main/index.js` (~0.95 MB) and `.webpack/renderer/main_window/index.js` (~1.46 MB).
- Relevant native dependencies in package metadata: `node-hid` 3.1.0, `usb` 2.16.0, `serialport` 12.0.0, `@warren-robobloq/quiklight` 1.24.1.
- User data: `%APPDATA%\quiklight-desktop\config.json`, logs under `logs\main.log`. Configuration is already persisted to disk, so the reported reset issue is best framed as unreliable restore/apply across lifecycle events, not simply missing persistence.

## Target device observed on the development machine

- USB HID `VID_1A86`, `PID_FE07`, interface 0 (MI_00), path under `\\?\HID#VID_1A86&PID_FE07&MI_00#...`.
- Vendor log reports model `000603`, firmware `1.9.4`, 63 LEDs, host display size 27 inches.
- Saved layout is a three-edge strip (17 / 29 / 17 LEDs) with the controller reporting three edges. These values are observations, not hard-coded assumptions for other units.

## Root-cause leads for the reported problems

These are leads extracted from the bundle and logs. They are not yet confirmed by hardware measurement and must be validated before they are cited as final root causes.

1. **Screen sync latency and capture cadence** — the main bundle launches a screen-sampling worker with timer-derived parameters (sync speed plus fixed offsets) and a separate mouse/optimization worker that gates frame consumption through a queue. The native capture core and worker semantics need instrumented measurement; likely contributors are fixed-rate scheduling, queued frames, and synchronous device writes.
2. **Sync switch reports on while no sync occurs** — sync state is derived from a device status report (`0xF1`) with a short timeout, and a number of start paths set worker state and device status separately. The vendor bundle also references a sync-status action (13) distinct from the streaming action. A single explicit handshake/state machine is needed.
3. **Pickup mode ineffective** — computer-audio capture is entered only for a specific effect/rhythm combination (`effectType == 3`, `rhythmType == 1`) after checking firmware compatibility; other paths try a controller-side effect. Failure can therefore look like a dead microphone path when the device is in a different effect state or the PC capture worker did not start.
4. **State loss after sleep/restart** — config is on disk, but startup paths rebuild worker/device state from several stored flags (`isSyncScreen`, `isSwitchOn`, effect fields) without an explicit reconciliation pass. Some restore paths start the screen worker before the device status is known; failures leave the UI and hardware disagreeing.
5. **Color appearance** — renderer-side color helpers convert through HSL and integer-truncate channels, and apply a light-compression clamp when R+G+B exceeds 255. The native sampler may also average in encoded space. The new pipeline will average and smooth in linear light and apply one explicit output transform.
6. **Resource spikes** — Chromium plus multiple workers plus native capture per mode creates a large baseline. Queueing frames while the HID path is busy can also produce bursts when the pipeline catches up.

## Protocol observations

See [PROTOCOL.md](PROTOCOL.md) for byte layouts, sources and test vectors. Public implementations disagree on the exact SC payload encoding, entry action and audio-rhythm command payload for this controller family. Those items are explicitly marked unverified; FLighter sends nothing to real hardware during automated testing and will resolve them with bounded, low-brightness probes only after authorization.

## Clean-room practice

- No vendor JavaScript, native binary code, icons, fonts, sounds or artwork is copied into FLighter.
- Public protocol facts are cross-checked against at least two independent sources where available, and against this device after authorization.
- MIT sources used for code or design influence are credited in NOTICE.md. GPL projects are not copied.
