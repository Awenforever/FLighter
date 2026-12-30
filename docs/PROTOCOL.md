# USB HID protocol notes

> Status: **hardware-verified on 2026-12-30** for model 000603, firmware 1.9.4, 63 LEDs at ≤20% brightness. Remaining open items (upper safe frame-rate / visual-artifact sweep, 0xF1 cadence, other firmwares) are marked below. Do not generalize to other units without a bounded probe.

## Identification

| Field | Value |
|---|---|
| Vendor / product | `0x1A86` / `0xFE07` |
| HID interface | Interface 0, vendor usage page `0xFF00` |
| HID reports | **65 bytes including report ID `0x00`** (1 ID byte + 64 frame bytes) on firmware 1.9.4 |
| Max frame bytes per report | 64 |
| Device family | Robobloq QuikLight / DX-Light USB LED controller |

Interface 1 can enumerate as a keyboard and must never be opened by FLighter. The vendor tool and other lighting tools can open the same HID interface concurrently; FLighter refuses live output when another controller is detected and runs only a single device owner.

## RB command frame

```text
offset:  0   1   2      3    4       5..n-2     n-1
value:  R   B   size   id   action   payload   checksum
```

- `size` is the total frame length in bytes, including header and checksum; one byte, so the maximum is 255.
- `checksum` is the wrapping sum of all preceding bytes modulo 256 (for **outgoing** commands).
- Message ids correlate command responses; FLighter uses 1..=254 and wraps from 254 to 1.

## SC stream frame

```text
offset:  0   1   2..3       4    5       6..n-2     n-1
value:  S   C   size_be16   id   action   payload   checksum
```

- `size_be16` is the total frame length in bytes, big-endian, including header and checksum.
- Action `0x80` with a payload of **five-byte section groups** `[start, R, G, B, end]` is the verified screen-sync encoding on firmware 1.9.4.
- Checksum rule is the same wrapping sum.

## HID transport

- A logical frame is split into **64-byte chunks**; each chunk becomes one **65-byte report** with report ID `0x00` first and zero padding in the final report. Windows reports `InputReportByteLength = OutputReportByteLength = 65` on the target device. (Earlier notes said 64-byte reports / 63-byte chunks; hardware measurement corrected this.)
- Reports of one frame are written consecutively; no other command may interleave.
- Commands with responses are serialized and matched by message id with bounded timeouts. Streaming frames do not wait for an acknowledgement.
- Input responses: some firmware 1.9.4 responses do not carry a valid arithmetic checksum (the `readDeviceInfo` frame ends in `0x00`; the `0x87` acknowledgement also fails the sum check, while `0x97` acknowledgements validate). The vendor application never validates input checksums; FLighter accepts a zero trailing byte on `readDeviceInfo` and ignores unrelated/status input frames while waiting for the matching id/action.

## Action codes

| Code | Name | Payload | State |
|---:|---|---|---|
| 13 (`0x0D`) | `setSyncScreenStatus` | unknown | **Not needed for HID screen sync** on firmware 1.9.4 (SC section streaming worked without it); vendor BLE/dongle paths use it. Not sent by FLighter. |
| 128 (`0x80`) | `setSyncScreen` | SC frame + five-byte section groups | **Verified on hardware** (see below) |
| 130 (`0x82`) | `readDeviceInfo` | none | **Verified on hardware** |
| 133 (`0x85`) | `setLedEffect` | type, index | known; not exposed in FLighter 1.0 |
| 134 (`0x86`) | `setSectionLED` | groups of `[start, R, G, B, end]` | **Verified on hardware** (whole-strip colours and black) |
| 135 (`0x87`) | `setBrightness` | 0..100 | **Verified on hardware** (5%, 20%) |
| 137 (`0x89`) | `setAutoOff` | two bytes | low priority; unverified |
| 138 (`0x8A`) | `setDynamicSpeed` | 5..100 | known; built-in effects only |
| 139 (`0x8B`) | `setSoundSensitivity` | 5..100 | built-in microphone only |
| 145 (`0x91`) | `setExternalAudio` | 16-bit value | unverified; not used by FLighter |
| 151 (`0x97`) | `turnOffLight` | none | **Verified on hardware** (acknowledgement valid) |
| 152 (`0x98`) | `setComputerRhythm` | type, level 0..100 | unverified; FLighter renders audio PC-side |

`readDeviceInfo` response fields from independent notes (verified against the real response): device id at frame offsets 5..=7, configured display size at 8, LED count at 11, UUID at 12..=19, firmware major/minor/patch at 21..=23.

## Hardware verification results (2026-12-30, model 000603, firmware 1.9.4)

- **Device info:** a real response reported model `000603`, screen size 27, **63 LEDs**, firmware `1.9.4` and a UUID matching the vendor configuration. The frame ends with `0x00` rather than the arithmetic checksum (see HID transport above).
- **Static colour / brightness / off:** RB `0x86` with `[1, R, G, B, 0xFE]` lights the whole strip; `0x87` changes brightness; `0x97` four times (20 ms apart) followed by a black `0x86` frame leaves the strip dark. Visual checks were done via a phone camera at 5–20% brightness.
- **Screen sync (resolved encoding conflict):** the device accepts **SC frames** (`S C size_be16 id 0x80 payload checksum`) whose payload is **five-byte section groups** `[start, R, G, B, end]`. Uniform one-section frames and multi-section frames from the live daemon were verified; 15 fps probe streaming and 30 fps live streaming produced visible colour updates. Recommended default: `SyncEncoding::Sections`, 30 fps, ≤32 sections (hardware accepts up to 48, see below).
- **Rejected screen-sync payload variants on this firmware:** SC frame `0x80` with per-LED RGB triplets; RB frame `0x80` with five-byte sections; RB frame `0x80` with four zero prefix bytes + RGB triplets. These either left the strip dark or produced a steady red fallback, never the requested colours.
- **Sync entry handshake:** none required for SC-section streaming (no `0x0D` or `0x02` command was sent).
- **Section limit:** swept with `flighterctl probe sections <count>` and phone-camera captures at 8% brightness. 1, 8, 16, 32, 40, 44, 46 and 48-section SC frames rendered the requested alternating red/blue pattern; a 49-section frame (252-byte SC frame) left the strip dark in repeated captures. `MAX_SECTIONS` is therefore 48; the conservative default stays 32 sections.
- **Send rate:** 15 fps (probe) and 30 fps (live daemon) verified visually; a 60 fps probe stream sent 720 frames in 12 s (60.0 fps, green phase visible on the phone camera) without error after fractional-millisecond pacing was fixed (see the probe `--fps` change). Upper safe rate / visual-artifact sweep at high fps is still pending. Keep 30 fps as the default.
- **Status report `0xF1`:** the vendor bundle parses input RB frames with action byte 4 = `0xF1` and reads byte 6 as a boolean sync status. A 10 s idle `probe listen` (no writes) received 0 reports and 0 `0xF1` frames, and no unsolicited input reports appeared while draining acknowledgements after streaming; trigger, cadence and reliability remain unverified. FLighter does not depend on `0xF1`.
- **Audio:** FLighter captures audio on the PC and streams section colour frames. WASAPI loopback was verified on hardware (silence flag `audio_no_signal` true/false, sweep tone produced changing LED colours). Device-side audio actions `0x91`/`0x98` were not used.

## Reference test vectors

All values assume message id 2:

| Command | Frame |
|---|---|
| brightness 50 | `52 42 07 02 87 32 56` |
| turn off (`0x97`) | `52 42 06 02 97 33` |
| whole strip red via sections | `52 42 0B 02 86 01 FF 00 00 FE 25` |
| whole strip black via sections | `52 42 0B 02 86 01 00 00 00 FE 26` |
| read device info | `52 42 06 02 82 1E` |
| SC frame, action 128, payload of ten `0x01` bytes | `53 43 00 11 02 80 01 01 01 01 01 01 01 01 01 01 33` |
| real 1.9.4 `readDeviceInfo` response (observed; trailing byte `0x00`) | `52 42 19 02 82 00 06 03 1B 01 00 3F CD AB 4A 60 2D BD 44 C9 E5 01 09 04 00` |

These vectors are covered by unit tests in `crates/flighter-core/src/protocol.rs`; the real 1.9.4 response is accepted by the parser.

## Safety rules for live probing

- Only the device owner thread writes; all writes are serialized.
- Automated tests never open HID. Live probing goes through `flighterctl probe ... --allow-hardware`: explicit flag required, refuses while a competing lighting app is running, caps brightness at 10%, holds static colours ≤15 s and streams ≤30 s, and always ends with the off sequence.
- Never write brightness above the requested test cap during protocol probing; never send unknown command bytes while other lighting software is running.
- On any timeout, stale state or unexpected response, enter the bounded-retry path and surface the last raw exchange in local diagnostics.

## Sources

- quiklight-macos `docs/PROTOCOL.md` v1.3 (2026-12-16), MIT; cross-checked with its unit-test vectors.
- Local static inspection of the shipped vendor bundle action/frame builders (no code copied); see docs/REVERSE_ENGINEERING.md.
- dx-light-java and LightControl published hardware notes (MIT): capture/downscale, power limiting and section/rate limits.
- HyperHDR issue #1470 and its protocol comment.
- Direct hardware measurements on the target unit (2026-12-30, firmware 1.9.4).
