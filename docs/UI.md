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

English interface with the current bilingual build (mock device, window-only crops):

![English UI](screenshots/en-main.png)
![English settings — Behaviour](screenshots/en-settings-behaviour.png)

## Theme, onboarding and update/uninstall surfaces (2026-12-31)

- **Theme:** every structural colour comes from the Slint `export global Theme` palette (dark = original warm graphite, light = warm paper). `ui.theme` is 跟随系统 / 浅色 / 深色; 跟随系统 resolves `AppsUseLightTheme` from `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize` (cached about one second). The selector lives in Settings → Behaviour → 外观主题 and in the onboarding overlay.
- **First-run onboarding:** rendered as a full-window overlay while `ui.onboarding_done=false` (fresh configs; configs predating the field are treated as done). It lets the user pick the interface language and theme, reminds them to quit DX Light first, offers the optional 登录时自动启动 toggle and finishes with 完成并开始. All controls keep accessible roles/labels and keyboard focus.
- **Software update:** Settings → Diagnostics has a 软件更新 section with 检查更新, an optional 下载并安装 vX button (shown only when a newer GitHub release exists) and 启动时自动检查更新 toggle. Network work runs on a worker thread; the UI poll publishes status text in the active language. Downloaded installers are verified against the release's SHA256SUMS.txt before they are written/launched.
- **Uninstall guidance:** the Diagnostics tab shows an 卸载 FLighter section. Installed copies (sibling `unins000.exe`) get an 打开卸载程序 button that launches the system uninstaller; portable copies get instructions to delete the program folder. Settings under `%LOCALAPPDATA%\FLighter` are intentionally preserved.
- **Direct launch:** if the single-instance pipe is not available at UI start, the UI starts the sibling `flighter-daemon.exe --background` (hidden) and shows the normal offline state until the first poll succeeds.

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
- Custom controls expose Slint accessibility metadata: mode keys and chips are
  `button` roles with labels and default actions, toggles are `checkbox` with
  `accessible-checked`, sliders expose `slider` role, label, value/min/max/step
  and set-value/increment/decrement actions, colour swatches carry “颜色 #RRGGBB”
  labels, and the settings/close buttons have labels. A live screen-reader or
  keyboard walkthrough on a real desktop has **not** been performed yet.
- The Slint window uses `preferred-width/height` (1120×760 logical) so Win32
  DPI scaling works; earlier explicit width/height produced a correctly laid
  out but clipped window at 150% DPI.
- The window's native frame remains the Windows-drawn title bar (light or dark
  per system theme). Dark frame via DWM is a polish item.
- Trays are best-effort: if the current desktop refuses `Shell_NotifyIcon`
  (observed under an automation session), lock/suspend/wake listeners still
  run and the UI opens on demand.

## Adjustments after the second blind review

The second independent review scored the updated screens **7.5/10** and
confirmed the fixed slider, calm silence state, screen-sync copy and unified
audio glyph. It still found the flat section index unusable, no selected mark
on swatches, a caption contradicting the inline swatches, and mixed accent
colours. Changes made in round 2:

- **Settings are real tabs.** Seven chips (画面 / 拾音 / 布局 / 色彩 / 行为 / 日程 /
  诊断) each show only their own section in a scrollable panel, with the
  active chip highlighted. The colour picker is one click away instead of the
  fourth screen of a long scroll; the horizontal overflow and near-black
  horizontal scrollbar are gone.
- **Static colour is self-explanatory.** The hero caption now says “从下方色点
  直接更换颜色”, the six inline swatches carry a clear 3 px selection ring
  (white, or coral on the white swatch), and the settings colour tab marks the
  same selection.
- **Consistent accent.** All active mode glyphs and the active dot use the
  same coral (`#FF8A5C`); the logo remains the single fixed brand mark. The
  logo gradient is intentionally not state-driven — the “only saturated
  colour” rule refers to the lighting surface, not the mark.
- **Listening is not Off.** Audio silence keeps the hero headline bright and
  the ring as graphite outlines; Off dims the headline. The status word 安静中
  remains for an explicit silent-input cue.
- **Device footer** no longer repeats “模拟设备”; mock metadata is shown once.
- Selected-row detail text was raised to `#9AA0AA` (≥ 4.5:1 on selected cards).
- **UI pipe traffic moved onto the Slint event-loop thread** (a repeating
  Slint timer replaces the background poll thread) and connects use a bounded
  25 ms retry. The acceptance harness had caught a command being dropped when
  the daemon's single-client pipe was still re-arming; three consecutive
  29-check runs now pass.

Sample of the tabbed colour panel: [screenshots/settings-color.png](screenshots/settings-color.png).

## Adjustments after the third blind review

The third independent review scored the screens **8/10**, verifying the
rainbow-slider fix, calm audio-silence LEDs, accurate screen-sync copy, inline
picker with visible selection ring, contrast pass and real settings tabs. It
flagged two P1s: the undimmed settings sheet cut the mode cards as if broken,
and settings chrome still used `#FF6A3D` while mode keys used `#FF8A5C`.
Changes made in round 3:

- **Settings is a real layer.** Opening the sheet now shows a 50 % black scrim
  over the operating surface (click the scrim to dismiss); clipped cards read
  as dimmed background instead of a broken crop. The sheet pill is renamed
  完成 (not 关闭, which is the lighting Off mode) and enlarged to 76×40 logical.
- **One accent token.** Toggles, active chips, selected rows, focus dots,
  default seam and connection dot all use `#FF8A5C`; the palette swatch
  `#FF6A3D` remains the actual coral colour value it represents.
- **One palette of eight colours** in the same order in the static stage and
  the colour tab (`#FFB46E, #FF6A3D, #FFD9A0, #F4F1EA, #5ED6FF, #6C7BFF,
  #B06CFF, #FF5C8A`), with the same white/coral selection ring.
- **Clearer selection and glyphs.** The active mode card gets a warm border,
  active tabs get a bold label plus a small under-dot (not colour alone), the
  static glyph is now an outlined circle-with-dot matching its line-icon
  siblings. Tab row padding matches the panel width.
- **Cleaner main surface.** The mock connection capsule says only 已连接 (mock
  identity appears once in the device line); the power-limit control gained a
  one-line explanation of the R+G+B ≤ 255 cap.

## Self-test seams

- `flighter-ui --settings` opens with the settings sheet visible;
  `--settings-tab <0..6>` opens a specific tab.
- `flighter-ui --selftest` drives the same Slint callbacks a pointer would
  (mode, brightness, autostart, schedule add), then prints the daemon and UI
  state; it is used by the mock acceptance run.
- `flighterctl` gives scripted access to mode, power, brightness, colour,
  config JSON and full state for regression checks without pointer input.

## Windows UI Automation verification

Slint exposes the real controls through Microsoft UI Automation on Windows, so
assistive technology can address them out of process. `scripts/uia-accessibility-check.ps1`
launches the daemon in `--mock-device` mode plus the Slint UI, attaches from a
separate process through `AutomationElement.FromHandle`, and drives the actual
accessible controls:

- four mode buttons and the settings button expose `Button` role with
  descriptive names and `InvokePattern`;
- the brightness slider exposes `Slider` role, name, `RangeValuePattern`
  (0..100, default 60) and updates the daemon to 55 plus the 55 % label;
- the settings sheet opens/closes through `InvokePattern`; all seven tabs are
  named buttons; the colour tab exposes eight named colour swatches, three
  `RangeValue` sliders (saturation, gamma, smoothing) and a `CheckBox` toggle
  (power limit, On); invoking a swatch changes `static_color` in the daemon;
- the behaviour tab exposes `CheckBox` toggles for autostart (Off → On in mock
  config, no real task is written) and lock-off (On → Off), and their
  `TogglePattern` states follow the daemon snapshot;
- invoking screen mode reaches the daemon and the UI shows `SCREEN SYNC`;
  invoking off releases the lights (all-black preview).

The check is 35 assertions and passes on both debug and release builds
(repeated runs). It is an automated accessibility-tree check, not a screen-
reader listening test: Narrator/NVDA speech output, focus order under a
physical keyboard-only walkthrough, and the real-device UI flow are still
listed as pending in `docs/RELEASE_ACCEPTANCE.md`.
