# USB HID protocol notes

> Status: **draft; hardware verification pending**. Every byte used for live control must be confirmed against the target device (model 000603, firmware 1.9.4) before release. Automated tests use the vectors below and a mock transport.

## Identification

| Field | Value |
|---|---|
| Vendor / product | `0x1A86` / `0xFE07` |
| HID interface | Interface 0, vendor usage page `0xFF00` |
| HID reports | 64 bytes including report ID `0x00` |
| Max frame bytes per report | 63 |
| Device family | Robobloq QuikLight / DX-Light USB LED controller |

Interface 1 can enumerate as a keyboard and must never be opened by FLighter. The vendor tool and other lighting tools can open the same HID interface concurrently; FLighter will refuse live output when another controller is detected and will run only a single device owner.

## RB command frame

```text
offset:  0   1   2      3    4       5..n-2     n-1
value:  R   B   size   id   action   payload   checksum
```

- `size` is the total frame length in bytes, including header and checksum; one byte, so the maximum is 255.
- `checksum` is the wrapping sum of all preceding bytes modulo 256.
- Message ids correlate command responses; FLighter uses 1..=254 and wraps from 254 to 1.

## SC stream frame

```text
offset:  0   1   2..3       4    5       6..n-2     n-1
value:  S   C   size_be16   id   action   payload   checksum
```

- `size_be16` is the total frame length in bytes, big-endian, including header and checksum.
- Action `0x80` is used for the screen-sync stream.
- Checksum rule is the same wrapping sum.

## HID transport

- A logical frame is split into 63-byte chunks; each chunk becomes one 64-byte report with report ID `0x00` first and zero padding in the final report.
- Reports of one frame are written consecutively; no other command may interleave.
- Commands with responses are serialized and matched by message id with bounded timeouts. Streaming frames do not wait for an acknowledgement.

## Action codes

The table is the union of published independent notes and local static inspection. Entries marked *unverified* are never sent by automated tests or by the first live build until a controlled probe confirms them.

| Code | Name | Payload | State |
|---:|---|---|---|
| 13 (`0x0D`) | `setSyncScreenStatus` | unknown; vendor bundle passes `1` on entry | unverified |
| 128 (`0x80`) | `setSyncScreen` | screen-sync stream | see payload conflict below |
| 130 (`0x82`) | `readDeviceInfo` | none | supported by independent notes; confirm offsets on 1.9.4 |
| 133 (`0x85`) | `setLedEffect` | type, index | known; not exposed in FLighter 1.0 |
| 134 (`0x86`) | `setSectionLED` | groups of `[start, R, G, B, end]` | known; groups limited by firmware |
| 135 (`0x87`) | `setBrightness` | 0..100 | known |
| 137 (`0x89`) | `setAutoOff` | two bytes | low priority; verify |
| 138 (`0x8A`) | `setDynamicSpeed` | 5..100 | known; built-in effects only |
| 139 (`0x8B`) | `setSoundSensitivity` | 5..100 | built-in microphone only |
| 145 (`0x91`) | `setExternalAudio` | 16-bit value | unverified |
| 151 (`0x97`) | `turnOffLight` | none | unverified framing; black-section fallback exists |
| 152 (`0x98`) | `setComputerRhythm` | type, level 0..100 | unverified payload layout |

`readDeviceInfo` response fields from independent notes: device id at frame offsets 5..=7, configured display size at 8, LED count at 11, UUID at 12..=19, firmware major/minor/patch at 21..=23. Parsers must reject impossible lengths and preserve raw bytes for diagnostics.

## Known conflicts to resolve on hardware

1. **SC payload encoding.** One independent Rust implementation documents RGB triplets, one per LED, in an SC frame. Other independent implementations and static vendor code describe five-byte section-like groups (`[start, R, G, B, end]`) or a compressed representation for screen sync. FLighter implements frame construction separately from payload encoding so the verified layout can be selected without touching transport code.
2. **Sync entry handshake.** Vendor code has an action-13 sync-status path plus action-128 streaming. Whether the device requires action 13 before stream frames on firmware 1.9.4 is unverified.
3. **Computer-audio path.** The vendor bundle uses a computer-rhythm action (`0x98`) with a compatibility gate, while other implementations describe external-audio action `0x91`. FLighter will prefer PC-side rendering of LED colours using the confirmed stream command and treat device-side audio commands as optional optimization only after verification.
4. **Section limit.** Independent reports cite limits between about 32 and 48 colour sections per frame before visual artifacts. The safe default is 32; the real limit is measured per firmware.
5. **Send rate.** Reports warn that driving faster than the controller can consume causes mixed/incorrect colours. FLighter defaults to 30 frames per second with latest-frame-wins and only raises the rate after a controlled sweep on the target unit.
6. **Status report `0xF1`.** The vendor parses a status byte for sync state. Its exact semantics, cadence and reliability need confirmation; the UI must not equate "no status within 500 ms" with "sync failed".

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

These vectors are covered by unit tests in `crates/flighter-core/src/protocol.rs`.

## Safety rules for live probing

- Only the device owner thread writes; all writes are serialized.
- Automated tests never open HID. `flighterctl` requires an explicit hardware flag and defaults to a low-brightness, auto-off test profile.
- Never write brightness above the requested test cap during protocol probing; never send unknown command bytes while other lighting software is running.
- On any timeout, stale state or unexpected response, enter the bounded-retry path and surface the last raw exchange in local diagnostics.

## Sources

- quiklight-macos `docs/PROTOCOL.md` v1.3 (2026-12-16), MIT; cross-checked with its unit-test vectors.
- Local static inspection of the shipped vendor bundle action/frame builders (no code copied); see docs/REVERSE_ENGINEERING.md.
- dx-light-java and LightControl published hardware notes (MIT): capture/downscale, power limiting and section/rate limits.
- HyperHDR issue #1470 and its protocol comment.
