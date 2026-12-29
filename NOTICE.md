# Third-party notices

FLighter is an independent interoperable implementation. It is not affiliated with or endorsed by Robobloq, DX-Light, or any other hardware vendor. No vendor application code or assets are redistributed in this repository.

The following MIT-licensed projects informed the protocol notes, architecture, and (where explicitly marked in source) may be adapted with attribution. Their copyright and permission notices are reproduced under the MIT terms below.

## quiklight-macos
- Copyright (c) 2026 Anton Belitskiy
- Source: https://github.com/antonbru/quiklight-macos
- Use: RB/SC protocol notes, HID interface-0 behavior, device info parsing, sleep/reconnect findings.

## rust-light
- Copyright (c) 2026 halder-sajal
- Source: https://github.com/halder-sajal/rust-light
- Use: Slint desktop architecture, Windows capture/latest-frame-wins design notes, config/layout/CI lessons.

## dx-light-java
- Copyright (c) 2026 Léventé Nagy
- Source: https://github.com/levyndot/dx-light-java
- Use: DXGI downscale and device safety findings (send-rate and segment limits, power limiting).

## LightControl
- Copyright (c) 2026 LightControl Contributors
- Source: https://github.com/DanielEckert-hsrt/LightControl
- Use: firmware 1.9.4 observations, WASAPI loopback design notes, compressed section limit findings.

## MIT terms

MIT License

The MIT permission and warranty terms below apply to the named work:

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## Evaluated but not copied

- `Furkan-x1/quiklight-windows` is GPL-3.0. It is used only as a behavioral benchmark candidate; no source code is copied into this MIT repository.
- `awawa-dev/HyperHDR` (MIT) is referenced for public protocol discussion and capture/audio architecture; no source code is copied.
- `Kevinsillo/quiklight-x11` and its forks are referenced for public behavior notes only; no source code is copied.

## Slint

The native UI is built with **Slint 1.19.1** (https://slint.dev), used under the
Slint Royalty-free 2.0 license option (the crate is published as
GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0).
FLighter's own source remains MIT-licensed; this notice does not relicense Slint.
The required `AboutSlint` attribution is shown at the bottom of the Settings
sheet, and this NOTICE is shipped alongside the binaries. No Slint source is
modified or vendored in this repository.

## Other runtime dependencies (selected)

- realfft / rustfft — MIT/Apache-2.0, FFT used by audio analysis.
- wasapi (HEnquist) — MIT, WASAPI bindings.
- windows / windows-core (microsoft) — MIT OR Apache-2.0, Win32 bindings.
- serde / serde_json — MIT OR Apache-2.0, configuration and IPC serialization.
- crossbeam-channel — MIT OR Apache-2.0, bounded engine event queue.
Full transitive versions and licenses are pinned in `Cargo.lock` and can be
enumerated with `cargo metadata`.
