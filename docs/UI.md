# FLighter UI — design record

Status: M2/M3 in progress (2026-12-30). The UI below is the real Slint window
running against a mock daemon on Windows; screenshots are client-area captures
at 150% DPI and were taken from the running process, not synthesized from
markup.

![Static colour](screenshots/static.png)
![Screen sync](screenshots/screen.png)
![Audio reactive](screenshots/audio.png)
![Off](screenshots/off.png)
![Settings](screenshots/settings.png)

## What the reference review changed

Reviewed before the first Slint line was written:

- **DX Light 3.7.21 (user-supplied screenshot).** Large gradient wallpaper,
  device list on the left, hue + brightness sliders, three rows of round icon
  buttons (screen, 7 “scene” icons, 7 “audio” icons), gear in the top-right.
  Good: brightness is a single dominant slider and the modes are one click
  away. Kept out: the saturated wallpaper competes with the light itself,
  the 21 ambiguous icons hide what the modes actually do, and settings from
  three screens are piled into one page with small circular targets.
- **[Linear](https://linear.app/).** Near-black canvas, hairline 1px borders,
  white type with a single muted secondary tone, product frame as hero.
  Adopted: graphite surfaces, hairline cards, small tracked uppercase
  eyebrows, calm hierarchy.
- **[Philips Hue](https://www.philips-hue.com/en-us).** “Play screen sync”
  headline over a full-bleed photo. Adopted the idea that colour is the hero
  image, not a decorative gradient; because FLighter has no photo assets, the
  hero image is the real LED strip itself.
- **[Teenage Engineering OP-1](https://teenage.engineering/products/op-1).**
  Hardware as product hero, tactile grid of keys, sparse captions. Adopted
  the tactile mode keys and the “device outline” framing of the monitor.
- **[Raycast](https://www.raycast.com/).** Black stage, one accent colour
  streak, big headline, small pill footnote. Adopted the one-accent rule:
  the accent is derived from the live light, not fixed.

## Three composition drafts

1. **Instrument console** — left device list, hue wheel and brightness on the
   right, circular mode icons underneath. Closest to the vendor app. Rejected:
   repeats the hierarchy and vague icon grid the user complained about, and
   gives no place for calibration, schedules or diagnostics without paging.
2. **Light rail around the room** — the LED ring is the hero, wrapped around
   a monitor outline; four equal mode keys sit under it like hardware; a
   single always-visible brightness rail anchors the bottom; everything that
   configures rather than operates the light slides in as a right-hand sheet.
   **Chosen.**
3. **Single giant power dial** — one oversized power key with a ring control
   for brightness/colour temperature and all modes hidden behind a second
   page. Rejected: hides the four modes the product exists for and makes
   calibration and schedule editing a maze.

## Decisions that matter

1. **The light is the only saturated colour.** The hero draws one dot per LED
   (63 by default, 17 / 29 / 17) from the daemon's `live_leds` in controller
   wire order; the surrounding spill, slider fill and logo borrow from that
   colour. Off or disconnected returns to neutral graphite. The mock and real
   devices feed the same path, so the preview never invents a colour the
   strip did not receive.
2. **Modes are keys, not icons.** Four equal 102 px-high keys with distinct
   glyphs and one-line explanations: 同屏 / 拾音 / 静态 / 关闭. A small orange
   dot marks the active key. This replaces 21 unexplained round buttons with
   four self-explanatory targets.
3. **Operating state stays on one screen; configuration lives in a sheet.**
   The main surface is: live ring, mode keys, brightness. The settings sheet
   (画面 / 拾音 / 灯带布局 / 色彩与校准 / 行为与启动 / 日程 / 设备与诊断) edits
   the persisted configuration. It is 424 px wide, slides in over the stage
   and never steals the active mode/key from the keyboard focus.

## States

| State | What the stage shows | Source |
|---|---|---|
| Static colour | the calibrated colour as 63 dots plus the hex value and brightness | daemon snapshot (`live_leds`, `config.static_color`) |
| Screen sync | sampled edge colours and the active backend / fps / operating status | capture worker → engine → snapshot |
| Audio reactive | spectrum/pulse/flow/meter colours, device name, “安静中” on silence | WASAPI worker → engine → snapshot |
| Off | empty ring, “灯光已关闭”, last mode remembered | engine desired state |
| Locked | “已锁屏”, output suppressed; restoring on unlock | WTS session event (when tray/platform thread runs) |
| Suspended | “系统已挂起”, reconnect on resume | power broadcast |
| Disconnected | “灯带未连接”, automatic retry visible | engine device state |
| Offline daemon | neutral “后台引擎未运行” without a crash | UI poll failure |

## Adjustments after the first blind review

An independent reviewer scored the first five screenshots 7/10 and flagged:
a fixed purple-to-red slider gradient that fought the single-accent rule, an
audio-silence hero of black holes on a dark card, “运行中 · 0 fps” copy, a
buried static-colour picker, low-contrast caption text, and an inconsistent
audio glyph. Changes made before merge:

- Every slider fill now takes `fill`; the brightness rail uses the live light
  colour and falls back to neutral grey; settings sliders are neutral. The
  mode-key glyphs are monochrome except the active accent.
- “Lit” now means actual light output (non-black `live_leds`), not merely
  `actual_power`. In audio silence and off, LEDs render as graphite outlines,
  the bottom bar and spill disappear, and no amber residue remains.
- Screen sync reports “已就绪 / 桌面实时取色 · 等待画面变化” when the capture
  worker is attached but no new frame is needed, and only says “运行中” with a
  real fps when frames are flowing; backend jargon moved to diagnostics.
- Static mode exposes six colour swatches directly in the stage (the same
  callback as the settings swatches); the settings sheet lists its seven
  sections at the top and has bottom padding.
- Window height reduced from 760 to 720 logical px to tighten the bottom band;
  duplicate resolution text removed from display rows.

## Accessibility and platform notes

- Minimum target height is 40 px logical for sliders, chips and colour
  dots, 32 px for toggle controls (each sits inside a 44 px row), and 102 px
  for mode keys. Body and caption text colours were measured against the
  warm-graphite palette at ≥ 4.5:1 (secondary text raised to #8A909A / #8A8795).
- The stage never conveys state by colour alone: every mode also has a label
  and an explanatory line, and the status capsule and hero copy name the
  state in words.
- Default font stack is Segoe UI Variable with Fallback to Segoe UI; right-to-left
  layout is not verified.
- The Slint window uses `preferred-width/height` (1120×760 logical) so Win32
  DPI scaling works; earlier explicit width/height produced a correctly laid
  out but clipped window at 150% DPI.
- The window's native frame remains the Windows-drawn title bar (light or dark
  per system theme). Dark frame via DWM is a polish item.
- Trays are best-effort: if the current desktop refuses `Shell_NotifyIcon`
  (observed under an automation session), lock/suspend/wake listeners still
  run and the UI opens on demand.

## Self-test seams

- `flighter-ui --settings` opens with the settings sheet visible.
- `flighter-ui --selftest` drives the same Slint callbacks a pointer would
  (mode, brightness, autostart, schedule add), then prints the daemon and UI
  state; it is used by the mock acceptance run.
- `flighterctl` gives scripted access to mode, power, brightness, colour,
  config JSON and full state for regression checks without pointer input.
