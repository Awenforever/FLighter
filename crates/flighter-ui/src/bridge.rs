//! Projection from IPC StateSnapshot to the Slint UI properties and callbacks.

use std::cell::Cell;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flighter_core::color::Rgb;
use flighter_core::config::{Config, UiLanguage, UiTheme};
use flighter_core::ipc::{Request, Response, StateSnapshot};
use flighter_core::model::{AudioMode, AudioSourceKind, Mode};
use flighter_core::schedule::{ScheduleAction, ScheduleRule};
use flighter_core::update::{UpdateRelease, is_newer};
use flighter_win::time::local_weekly_instant;
use flighter_win::update as win_update;
use slint::{Color, ComponentHandle, ModelRc, VecModel, Weak};

use crate::i18n;
use crate::{ChoiceRow, LedDot, MainWindow, ScheduleRow, Theme, mode_from_i32};

/// UI-side derived view of one daemon snapshot.
#[derive(Debug, Clone)]
pub struct UiState {
    pub snapshot: StateSnapshot,
    pub notice: Option<String>,
}

impl UiState {
    pub fn from_snapshot(snapshot: &StateSnapshot, notice: Option<String>) -> Self {
        Self {
            snapshot: snapshot.clone(),
            notice,
        }
    }
}

// ---------------------------------------------------------------------------
// Theme palette: dark keeps the original warm-graphite look, light is a warm
// paper counterpart. Slint's Theme global holds the active colours.
// ---------------------------------------------------------------------------

struct ThemePalette {
    bg: (u8, u8, u8),
    bg_deep: (u8, u8, u8),
    panel: (u8, u8, u8),
    panel_2: (u8, u8, u8),
    inset: (u8, u8, u8),
    control: (u8, u8, u8),
    control_hover: (u8, u8, u8),
    control_pressed: (u8, u8, u8),
    border: (u8, u8, u8),
    border_soft: (u8, u8, u8),
    border_strong: (u8, u8, u8),
    text: (u8, u8, u8),
    text_2: (u8, u8, u8),
    text_3: (u8, u8, u8),
    muted: (u8, u8, u8),
    dim: (u8, u8, u8),
    accent: (u8, u8, u8),
    accent_fill: (u8, u8, u8),
    track: (u8, u8, u8),
    knob: (u8, u8, u8),
    knob_border: (u8, u8, u8),
    good: (u8, u8, u8),
    warn_bg: (u8, u8, u8),
    warn_border: (u8, u8, u8),
    warn_text: (u8, u8, u8),
    error_bg: (u8, u8, u8),
    error_border: (u8, u8, u8),
    error_text: (u8, u8, u8),
    danger_pressed: (u8, u8, u8),
    danger_text: (u8, u8, u8),
    active_bg: (u8, u8, u8),
    active_border: (u8, u8, u8),
    active_border_strong: (u8, u8, u8),
    active_text: (u8, u8, u8),
    led_off_border: (u8, u8, u8),
    on_accent: (u8, u8, u8),
}

const DARK_PALETTE: ThemePalette = ThemePalette {
    bg: (10, 12, 15),
    bg_deep: (10, 11, 14),
    panel: (18, 20, 24),
    panel_2: (28, 32, 39),
    inset: (16, 18, 22),
    control: (21, 23, 28),
    control_hover: (30, 33, 39),
    control_pressed: (40, 44, 52),
    border: (38, 42, 50),
    border_soft: (32, 36, 43),
    border_strong: (48, 53, 63),
    text: (247, 244, 236),
    text_2: (221, 218, 211),
    text_3: (174, 179, 188),
    muted: (138, 144, 154),
    dim: (127, 133, 144),
    accent: (255, 138, 92),
    accent_fill: (255, 138, 92),
    track: (35, 39, 48),
    knob: (245, 242, 234),
    knob_border: (15, 17, 21),
    good: (123, 228, 166),
    warn_bg: (27, 22, 15),
    warn_border: (74, 55, 37),
    warn_text: (240, 199, 158),
    error_bg: (28, 18, 18),
    error_border: (78, 42, 42),
    error_text: (243, 178, 168),
    danger_pressed: (58, 36, 36),
    danger_text: (199, 163, 160),
    active_bg: (42, 31, 25),
    active_border: (90, 64, 51),
    active_border_strong: (138, 78, 54),
    active_text: (255, 243, 232),
    led_off_border: (74, 80, 92),
    on_accent: (27, 19, 15),
};

const LIGHT_PALETTE: ThemePalette = ThemePalette {
    bg: (244, 241, 234),
    bg_deep: (236, 231, 221),
    panel: (255, 255, 255),
    panel_2: (247, 244, 238),
    inset: (241, 236, 227),
    control: (238, 234, 225),
    control_hover: (229, 224, 214),
    control_pressed: (220, 214, 202),
    border: (221, 214, 201),
    border_soft: (232, 226, 215),
    border_strong: (199, 191, 176),
    text: (30, 28, 25),
    text_2: (69, 65, 58),
    text_3: (94, 89, 79),
    muted: (123, 116, 104),
    dim: (140, 132, 118),
    accent: (201, 74, 30),
    accent_fill: (232, 84, 38),
    track: (220, 213, 200),
    knob: (255, 255, 255),
    knob_border: (217, 210, 197),
    good: (21, 128, 61),
    warn_bg: (255, 245, 232),
    warn_border: (242, 194, 122),
    warn_text: (138, 75, 18),
    error_bg: (253, 237, 237),
    error_border: (243, 180, 180),
    error_text: (158, 28, 28),
    danger_pressed: (250, 212, 212),
    danger_text: (180, 58, 58),
    active_bg: (253, 236, 226),
    active_border: (241, 196, 165),
    active_border_strong: (224, 138, 82),
    active_text: (58, 36, 21),
    led_off_border: (190, 181, 166),
    on_accent: (255, 255, 255),
};

thread_local! {
    static APPLIED_LIGHT: Cell<Option<bool>> = const { Cell::new(None) };
    static SYSTEM_THEME: Cell<Option<(Instant, bool)>> = const { Cell::new(None) };
}

fn system_prefers_light_cached() -> bool {
    SYSTEM_THEME.with(|slot| {
        if let Some((at, value)) = slot.get()
            && at.elapsed() < Duration::from_secs(1)
        {
            return value;
        }
        let value = flighter_win::theme::system_prefers_light_theme();
        slot.set(Some((Instant::now(), value)));
        value
    })
}

fn rgb(color: (u8, u8, u8)) -> Color {
    Color::from_rgb_u8(color.0, color.1, color.2)
}

fn apply_palette(theme: &Theme, p: &ThemePalette) {
    theme.set_bg(rgb(p.bg));
    theme.set_bg_deep(rgb(p.bg_deep));
    theme.set_panel(rgb(p.panel));
    theme.set_panel_2(rgb(p.panel_2));
    theme.set_inset(rgb(p.inset));
    theme.set_control(rgb(p.control));
    theme.set_control_hover(rgb(p.control_hover));
    theme.set_control_pressed(rgb(p.control_pressed));
    theme.set_border(rgb(p.border));
    theme.set_border_soft(rgb(p.border_soft));
    theme.set_border_strong(rgb(p.border_strong));
    theme.set_text(rgb(p.text));
    theme.set_text_2(rgb(p.text_2));
    theme.set_text_3(rgb(p.text_3));
    theme.set_muted(rgb(p.muted));
    theme.set_dim(rgb(p.dim));
    theme.set_accent(rgb(p.accent));
    theme.set_accent_fill(rgb(p.accent_fill));
    theme.set_track(rgb(p.track));
    theme.set_knob(rgb(p.knob));
    theme.set_knob_border(rgb(p.knob_border));
    theme.set_good(rgb(p.good));
    theme.set_warn_bg(rgb(p.warn_bg));
    theme.set_warn_border(rgb(p.warn_border));
    theme.set_warn_text(rgb(p.warn_text));
    theme.set_error_bg(rgb(p.error_bg));
    theme.set_error_border(rgb(p.error_border));
    theme.set_error_text(rgb(p.error_text));
    theme.set_danger_pressed(rgb(p.danger_pressed));
    theme.set_danger_text(rgb(p.danger_text));
    theme.set_active_bg(rgb(p.active_bg));
    theme.set_active_border(rgb(p.active_border));
    theme.set_active_border_strong(rgb(p.active_border_strong));
    theme.set_active_text(rgb(p.active_text));
    theme.set_led_off_border(rgb(p.led_off_border));
    theme.set_on_accent(rgb(p.on_accent));
}

/// Resolve the configured theme preference against the Windows app theme and
/// apply it to the Slint Theme global. Cheap when the result is unchanged.
pub fn apply_theme_for(window: &MainWindow, selection: UiTheme) {
    let light = match selection {
        UiTheme::Light => true,
        UiTheme::Dark => false,
        UiTheme::System => system_prefers_light_cached(),
    };
    let changed = APPLIED_LIGHT.with(|cell| {
        if cell.get() == Some(light) {
            false
        } else {
            cell.set(Some(light));
            true
        }
    });
    if !changed {
        return;
    }
    let theme = window.global::<Theme>();
    if light {
        apply_palette(&theme, &LIGHT_PALETTE);
    } else {
        apply_palette(&theme, &DARK_PALETTE);
    }
}

fn slint_color(color: Rgb) -> Color {
    Color::from_rgb_u8(color.r, color.g, color.b)
}

pub fn apply_state(window: &MainWindow, state: &UiState) {
    let snapshot = &state.snapshot;
    let config = &snapshot.config;
    let runtime = &snapshot.runtime;

    // Switch the UI language before composing any translated strings.
    i18n::apply(config.ui.language);
    window.set_ui_language(match config.ui.language {
        UiLanguage::System => 0,
        UiLanguage::ZhCn => 1,
        UiLanguage::EnUs => 2,
    });
    window.set_ui_theme(match config.ui.theme {
        UiTheme::System => 0,
        UiTheme::Light => 1,
        UiTheme::Dark => 2,
    });
    apply_theme_for(window, config.ui.theme);
    window.set_show_onboarding(!config.ui.onboarding_done);
    window.set_update_auto_check(config.update.auto_check);

    window.set_connected(snapshot.device.connected);
    window.set_connection_text(
        (if snapshot.device.connected {
            if snapshot.device.mock {
                i18n::t("已连接", "Connected")
            } else if i18n::is_english() {
                format!("Connected · {} LED", snapshot.device.led_count)
            } else {
                format!("已连接 · {} LED", snapshot.device.led_count)
            }
        } else if runtime.suspended {
            i18n::t("系统已挂起", "System suspended")
        } else {
            i18n::t("灯带未连接", "Strip disconnected")
        })
        .into(),
    );

    window.set_mode(mode_index(runtime.actual_mode));
    window.set_power(runtime.actual_power);
    window.set_brightness(f32::from(config.brightness));
    window.set_static_color_hex(config.static_color.to_hex().into());
    window.set_autostart(snapshot.autostart_enabled || config.behavior.autostart);
    window.set_off_when_locked(config.behavior.off_when_locked);
    window.set_reverse(config.layout.reverse);
    window.set_depth(config.layout.depth_percent);
    window.set_capture_fps(f32::from(config.capture.target_fps));
    window.set_display_id(config.capture.display_id.clone().unwrap_or_default().into());
    window.set_audio_source(match config.audio.source {
        AudioSourceKind::SystemOutput => 0,
        AudioSourceKind::Microphone => 1,
    });
    window.set_audio_device_id(config.audio.device_id.clone().unwrap_or_default().into());
    window.set_audio_mode(match config.audio.mode {
        AudioMode::Spectrum => 0,
        AudioMode::Pulse => 1,
        AudioMode::Flow => 2,
        AudioMode::Meter => 3,
    });
    window.set_audio_palette(i32::from(config.audio.palette));
    window.set_sensitivity(config.audio.sensitivity);
    window.set_response_ms(config.audio.response_ms as f32);
    window.set_mirrored(config.audio.mirrored);
    window.set_saturation(config.color.saturation);
    window.set_gamma(config.color.gamma);
    window.set_smoothing_ms(config.color.smoothing_tau_ms);
    window.set_power_limit(config.color.power_limit);

    // Real LED preview.
    let dots: Vec<LedDot> = led_positions(config, snapshot.device.led_count as usize)
        .into_iter()
        .enumerate()
        .map(|(index, (x, y))| {
            let color = snapshot.live_leds.get(index).copied().unwrap_or(Rgb::BLACK);
            LedDot {
                x,
                y,
                fill: slint_color(color),
            }
        })
        .collect();
    window.set_leds(ModelRc::new(VecModel::from(dots)));

    // Hero presentation. "Live" means light is actually being emitted: an
    // audio-reactive strip at silence or an off strip is graphite, not black holes.
    let lit = runtime.actual_power
        && snapshot.live_leds.len() >= 3
        && snapshot.live_leds.iter().any(|led| *led != Rgb::BLACK);
    let (a, b, c) = palette_colors(snapshot, config, lit);
    window.set_seam_a(a);
    window.set_seam_b(b);
    window.set_seam_c(c);
    window.set_live(lit);
    window.set_hero_bright(runtime.actual_power && runtime.actual_mode != Mode::Off);
    let (eyebrow, headline, subline, status) = hero_text(snapshot);
    window.set_eyebrow(eyebrow.into());
    window.set_headline(headline.into());
    window.set_subline(subline.into());
    window.set_hero_status(status.into());
    let counts = config.layout.resolve(snapshot.device.led_count as usize);
    window.set_count_label(
        format!(
            "{} LEDS · {} / {} / {}{}",
            snapshot.device.led_count,
            counts.left,
            counts.top,
            counts.right,
            if counts.bottom > 0 {
                format!(" / {}", counts.bottom)
            } else {
                String::new()
            }
        )
        .into(),
    );

    let model = if snapshot.device.model.is_empty() {
        "—"
    } else {
        snapshot.device.model.as_str()
    };
    let firmware = if snapshot.device.firmware.is_empty() {
        "—"
    } else {
        snapshot.device.firmware.as_str()
    };
    let backend_suffix = runtime
        .capture_backend
        .as_deref()
        .map(|value| format!(" · {value}"))
        .unwrap_or_default();
    window.set_device_text(
        (if i18n::is_english() {
            if snapshot.device.mock {
                format!("Mock device · Model {model} · Firmware {firmware}")
            } else {
                format!("Screen light bar · Model {model} · Firmware {firmware}")
            }
        } else if snapshot.device.mock {
            format!("模拟设备 · 型号 {model} · 固件 {firmware}")
        } else {
            format!("{} · 型号 {model} · 固件 {firmware}", snapshot.device.label)
        })
        .into(),
    );
    window.set_runtime_text(
        (if i18n::is_english() {
            format!(
                "Output {:?} · {} fps · sent {} frames · dropped {} · capture {} · audio {}{}",
                runtime.actual_mode,
                runtime.stream_fps,
                runtime.frames_sent,
                runtime.dropped_frames,
                runtime.capture_active,
                runtime.audio_active,
                backend_suffix
            )
        } else {
            format!(
                "实际输出 {:?} · {} fps · 已发送 {} 帧 · 丢弃 {} · 采集 {} · 拾音 {}{}",
                runtime.actual_mode,
                runtime.stream_fps,
                runtime.frames_sent,
                runtime.dropped_frames,
                runtime.capture_active,
                runtime.audio_active,
                backend_suffix
            )
        })
        .into(),
    );
    let error = runtime.last_error.clone().unwrap_or_default();
    window.set_error_text(error.into());
    window.set_notice_text(
        state
            .notice
            .clone()
            .or_else(|| snapshot.config_notice.clone())
            .unwrap_or_default()
            .into(),
    );

    // Schedules summary.
    let next = runtime
        .schedule_next_minutes
        .map(format_minutes)
        .unwrap_or_else(|| i18n::t("无即将到来的边界", "No upcoming boundary"));
    let active_rule = runtime
        .active_schedule_rule
        .clone()
        .unwrap_or_else(|| i18n::t("当前无生效规则", "No active rule"));
    let locked_suffix = if runtime.locked {
        i18n::t(" · 已锁屏", " · locked")
    } else {
        String::new()
    };
    window.set_schedule_text(
        (if i18n::is_english() {
            format!("{active_rule} · next change {next}{locked_suffix}")
        } else {
            format!("{active_rule} · 下一次变化 {next}{locked_suffix}")
        })
        .into(),
    );

    // Display and audio device options, filtered by the active audio source.
    let displays: Vec<ChoiceRow> = snapshot
        .displays
        .iter()
        .map(|display| ChoiceRow {
            id: display.id.clone().into(),
            label: display.name.clone().into(),
            detail: if display.primary {
                i18n::t("主显示器", "Primary display")
            } else {
                i18n::t("扩展显示器", "Secondary display")
            }
            .into(),
            active: config.capture.display_id.as_deref() == Some(display.id.as_str())
                || (config.capture.display_id.is_none() && display.primary),
        })
        .collect();
    window.set_displays(ModelRc::new(VecModel::from(displays)));

    let source = config.audio.source;
    let audio_devices: Vec<ChoiceRow> = snapshot
        .audio_devices
        .iter()
        .filter(|device| device.kind == source)
        .map(|device| ChoiceRow {
            id: device.id.clone().into(),
            label: device.name.clone().into(),
            detail: if device.is_default {
                i18n::t("系统默认", "System default")
            } else {
                i18n::t("可用", "Available")
            }
            .into(),
            active: config.audio.device_id.as_deref() == Some(device.id.as_str())
                || (config.audio.device_id.is_none() && device.is_default),
        })
        .collect();
    window.set_audio_devices(ModelRc::new(VecModel::from(audio_devices)));

    let schedules: Vec<ScheduleRow> = config
        .schedules
        .iter()
        .enumerate()
        .map(|(index, rule)| schedule_row(index, rule))
        .collect();
    window.set_schedules(ModelRc::new(VecModel::from(schedules)));
}

pub fn set_disconnected(window: &MainWindow) {
    window.set_connected(false);
    window.set_connection_text(i18n::t("后台未运行", "Daemon not running").into());
    window.set_live(false);
    window.set_power(false);
    window.set_mode(0);
    window.set_headline(i18n::t("后台引擎未运行", "Background engine is not running").into());
    window.set_subline(
        i18n::t(
            "请先启动 FLighter 后台；灯光状态仍保存在本地",
            "Start the FLighter daemon first; lighting settings remain saved locally",
        )
        .into(),
    );
    window.set_hero_status(i18n::t("离线", "Offline").into());
}

fn mode_index(mode: Mode) -> i32 {
    match mode {
        Mode::Off => 0,
        Mode::Screen => 1,
        Mode::Audio => 2,
        Mode::Static => 3,
    }
}

/// Place LEDs around the monitor outline using the same wire order as the
/// hardware: left bottom-to-top, top left-to-right, right top-to-bottom.
fn led_positions(config: &Config, led_count: usize) -> Vec<(f32, f32)> {
    let counts = config.layout.resolve(led_count);
    let mut points = Vec::with_capacity(counts.total());
    for index in 0..counts.left {
        let t = (index as f32 + 0.5) / counts.left.max(1) as f32;
        points.push((0.0, 1.0 - t));
    }
    for index in 0..counts.top {
        let t = (index as f32 + 0.5) / counts.top.max(1) as f32;
        points.push((t, 0.0));
    }
    for index in 0..counts.right {
        let t = (index as f32 + 0.5) / counts.right.max(1) as f32;
        points.push((1.0, t));
    }
    for index in 0..counts.bottom {
        let t = (index as f32 + 0.5) / counts.bottom.max(1) as f32;
        points.push((1.0 - t, 1.0));
    }
    if config.layout.reverse {
        points.reverse();
    }
    points
}

fn palette_colors(state: &StateSnapshot, _config: &Config, lit: bool) -> (Color, Color, Color) {
    if !lit {
        // Neutral graphite when nothing is lit: no leftover amber from a static
        // colour that is not currently being emitted.
        return (
            Color::from_rgb_u8(59, 65, 75),
            Color::from_rgb_u8(74, 80, 92),
            Color::from_rgb_u8(59, 65, 75),
        );
    }
    let sample = |fraction: f32| -> Color {
        let leds = &state.live_leds;
        let index = ((leds.len().saturating_sub(1)) as f32 * fraction) as usize;
        leds.get(index)
            .copied()
            .map(slint_color)
            .unwrap_or(Color::from_rgb_u8(255, 106, 61))
    };
    (sample(0.05), sample(0.5), sample(0.95))
}

fn hero_text(state: &StateSnapshot) -> (&'static str, String, String, String) {
    let config = &state.config;
    let runtime = &state.runtime;
    if runtime.suspended {
        return (
            "SYSTEM SLEEP",
            i18n::t("系统已挂起", "System suspended"),
            i18n::t(
                "唤醒后会核对日程并重新连接灯带",
                "After wake-up it re-checks schedules and reconnects the strip",
            ),
            i18n::t("挂起", "Suspended"),
        );
    }
    if !state.device.connected {
        return (
            "WAITING FOR LIGHT",
            i18n::t("等待灯带", "Waiting for strip"),
            i18n::t(
                "后台会自动重试连接；已有设置不会丢失",
                "The daemon retries automatically; your settings are kept",
            ),
            i18n::t("未连接", "Disconnected"),
        );
    }
    if runtime.locked && config.behavior.off_when_locked {
        return (
            "LOCKED",
            i18n::t("已锁屏", "Locked"),
            i18n::t(
                "解锁后恢复之前的模式与亮度",
                "Unlock restores the previous mode and brightness",
            ),
            i18n::t("锁屏熄灭", "Off while locked"),
        );
    }
    match runtime.actual_mode {
        Mode::Off => (
            "LIVE LIGHT",
            i18n::t("灯光已关闭", "Lights are off"),
            i18n::t(
                "从下方选择一种光，或调整亮度重新点亮",
                "Pick a mode below, or adjust brightness to light it",
            ),
            i18n::t("未点亮", "Not lit"),
        ),
        Mode::Screen => {
            let fps = runtime.stream_fps.round() as i32;
            let (subline, status) = if !runtime.capture_active {
                (
                    i18n::t("正在建立桌面采集…", "Starting desktop capture…"),
                    i18n::t("准备中", "Preparing"),
                )
            } else if fps >= 1 {
                (
                    if i18n::is_english() {
                        format!("Sampling the desktop · ~{fps} fps")
                    } else {
                        format!("桌面实时取色 · 约 {fps} fps")
                    },
                    i18n::t("运行中", "Running"),
                )
            } else {
                (
                    i18n::t(
                        "桌面实时取色 · 等待画面变化",
                        "Sampling the desktop · waiting for changes",
                    ),
                    i18n::t("已就绪", "Ready"),
                )
            };
            (
                "SCREEN SYNC",
                i18n::t("跟随屏幕", "Following screen"),
                subline,
                status,
            )
        }
        Mode::Audio => (
            "AUDIO REACTIVE",
            match config.audio.mode {
                AudioMode::Spectrum => i18n::t("频谱", "Spectrum"),
                AudioMode::Pulse => i18n::t("律动", "Pulse"),
                AudioMode::Flow => i18n::t("流动", "Flow"),
                AudioMode::Meter => i18n::t("电平", "Meter"),
            },
            format!(
                "{}{}",
                runtime
                    .audio_device
                    .clone()
                    .unwrap_or_else(|| i18n::t("正在打开拾音设备", "Opening audio device")),
                if runtime.audio_no_signal {
                    i18n::t(" · 安静中", " · quiet")
                } else {
                    String::new()
                }
            ),
            if runtime.audio_active {
                i18n::t("拾音中", "Listening")
            } else {
                i18n::t("准备中", "Preparing")
            },
        ),
        Mode::Static => (
            "STATIC COLOR",
            config.static_color.to_hex(),
            if i18n::is_english() {
                format!(
                    "Brightness {}% · pick a swatch below to change colour",
                    config.brightness
                )
            } else {
                format!("亮度 {}% · 从下方色点直接更换颜色", config.brightness)
            },
            i18n::t("稳定输出", "Steady"),
        ),
    }
}

fn schedule_row(index: usize, rule: &ScheduleRule) -> ScheduleRow {
    let days = if rule.days.len() == 7 {
        i18n::t("每天", "Every day")
    } else if rule.days.is_empty() {
        i18n::t("未选日期", "No days")
    } else {
        let names = if i18n::is_english() {
            ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
        } else {
            ["一", "二", "三", "四", "五", "六", "日"]
        };
        rule.days
            .iter()
            .map(|day| names[usize::from(*day).min(6)])
            .collect::<Vec<_>>()
            .join(" ")
    };
    let action = match &rule.action {
        ScheduleAction::Off => i18n::t("关闭", "Off"),
        ScheduleAction::On { mode, brightness } => {
            let name = match mode {
                Some(Mode::Screen) => i18n::t("同屏", "Screen"),
                Some(Mode::Audio) => i18n::t("拾音", "Audio"),
                Some(Mode::Static) | None => i18n::t("静态", "Static"),
                Some(Mode::Off) => i18n::t("关闭", "Off"),
            };
            match brightness {
                Some(level) => format!("{name} · {level}%"),
                None => name,
            }
        }
    };
    ScheduleRow {
        index: index as i32,
        title: if rule.label.trim().is_empty() {
            if i18n::is_english() {
                format!("Schedule {}", index + 1).into()
            } else {
                format!("日程 {}", index + 1).into()
            }
        } else {
            rule.label.clone().into()
        },
        time_text: format!("{:02}:{:02}", rule.at_minute / 60, rule.at_minute % 60).into(),
        days_text: days.into(),
        action_text: action.into(),
        enabled: rule.enabled,
    }
}

fn format_minutes(minutes: u32) -> String {
    if i18n::is_english() {
        if minutes < 60 {
            format!("{minutes} min later")
        } else if minutes < 1440 {
            format!("{} h {} min later", minutes / 60, minutes % 60)
        } else {
            format!("{} d {} h later", minutes / 1440, (minutes % 1440) / 60)
        }
    } else if minutes < 60 {
        format!("{minutes} 分钟后")
    } else if minutes < 1440 {
        format!("{} 小时 {} 分钟后", minutes / 60, minutes % 60)
    } else {
        format!("{} 天 {} 小时后", minutes / 1440, (minutes % 1440) / 60)
    }
}

/// Wire the Slint callbacks to daemon requests. Configuration callbacks send a
/// full normalized Config via UpdateConfig; the daemon is the only writer.

// ---------------------------------------------------------------------------
// Update controller: network work on a worker thread; Slint properties are
// published from the UI poll tick.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct UpdateShared {
    auto_checked: bool,
    checked: bool,
    checking: bool,
    downloading: bool,
    latest: Option<UpdateRelease>,
    error: Option<String>,
    installer_launched: bool,
}

/// Shared handle to the update worker state.
#[derive(Clone)]
pub struct UpdateController {
    shared: Arc<Mutex<UpdateShared>>,
}

impl Default for UpdateController {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateController {
    #[must_use]
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Mutex::new(UpdateShared::default())),
        }
    }

    fn begin_check(&self) -> bool {
        let Ok(mut shared) = self.shared.lock() else {
            return false;
        };
        if shared.checking || shared.downloading {
            return false;
        }
        shared.checking = true;
        shared.error = None;
        true
    }

    /// Start one background check per UI run when auto-check is enabled.
    pub fn auto_check(&self, enabled: bool) {
        if !enabled {
            return;
        }
        let first = {
            let Ok(mut shared) = self.shared.lock() else {
                return;
            };
            if shared.auto_checked {
                false
            } else {
                shared.auto_checked = true;
                true
            }
        };
        if first && self.begin_check() {
            self.spawn_check_worker();
        }
    }

    /// Manual "check for updates" from the UI.
    pub fn check_now(&self) {
        if let Ok(mut shared) = self.shared.lock() {
            shared.auto_checked = true;
        }
        if self.begin_check() {
            self.spawn_check_worker();
        }
    }

    fn spawn_check_worker(&self) {
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            let result = win_update::check_latest();
            if let Ok(mut state) = shared.lock() {
                state.checking = false;
                state.checked = true;
                match result {
                    Ok(release) => {
                        if is_newer(&release.tag, env!("CARGO_PKG_VERSION")) {
                            state.latest = Some(release);
                        } else {
                            state.latest = None;
                        }
                        state.error = None;
                    }
                    Err(error) => {
                        state.error = Some(error);
                    }
                }
            }
        });
    }

    /// One-click update: download + SHA-256 verify, then run the installer.
    pub fn install_now(&self) {
        let release = {
            let Ok(mut state) = self.shared.lock() else {
                return;
            };
            if state.checking || state.downloading {
                return;
            }
            let Some(release) = state.latest.clone() else {
                return;
            };
            state.downloading = true;
            state.error = None;
            state.installer_launched = false;
            release
        };
        let shared = self.shared.clone();
        std::thread::spawn(move || {
            let dir = win_update::update_staging_dir();
            let result = win_update::download_and_verify(&release, &dir);
            let installed = win_update::installed_uninstaller().is_some();
            match result {
                Ok(download) => {
                    let launch = if installed {
                        win_update::launch_silent_update(&download.path)
                    } else {
                        win_update::launch_installer_interactive(&download.path)
                    };
                    match launch {
                        Ok(()) => {
                            if let Ok(mut state) = shared.lock() {
                                state.downloading = false;
                                state.installer_launched = true;
                                state.error = None;
                            }
                            if installed {
                                // Give the helper a moment to start the installer,
                                // then exit so the UI's files can be replaced.
                                std::thread::sleep(Duration::from_millis(500));
                                std::process::exit(0);
                            }
                        }
                        Err(error) => {
                            if let Ok(mut state) = shared.lock() {
                                state.downloading = false;
                                state.error = Some(error);
                            }
                        }
                    }
                }
                Err(error) => {
                    if let Ok(mut state) = shared.lock() {
                        state.downloading = false;
                        state.error = Some(error);
                    }
                }
            }
        });
    }

    /// Publish the update state to the Slint window (UI thread only).
    pub fn publish(&self, window: &MainWindow) {
        let Ok(shared) = self.shared.lock() else {
            return;
        };
        let current = env!("CARGO_PKG_VERSION");
        let mut available = false;
        let mut can_install = false;
        let mut busy = false;
        let mut status = String::new();
        let mut action = String::new();
        if shared.checking {
            status = i18n::t("正在检查更新…", "Checking for updates…");
            busy = true;
        } else if shared.downloading {
            status = i18n::t(
                "正在下载并校验更新…",
                "Downloading and verifying the update…",
            );
            busy = true;
            available = shared.latest.is_some();
        } else if let Some(error) = &shared.error {
            status = format!("{} {error}", i18n::t("更新失败：", "Update failed:"));
            available = shared.latest.is_some();
            can_install = shared.latest.is_some();
        } else if shared.installer_launched {
            status = i18n::t("已启动安装程序。", "Installer launched.");
        } else if let Some(release) = &shared.latest {
            available = true;
            can_install = true;
            action = format!(
                "{} {}",
                i18n::t("下载并安装", "Download and install"),
                release.tag
            );
            status = if i18n::is_english() {
                format!(
                    "New version {} available (current v{current}).",
                    release.tag
                )
            } else {
                format!("发现新版本 {}（当前 v{current}）。", release.tag)
            };
        } else if shared.checked {
            status = if i18n::is_english() {
                format!("You're up to date (v{current}).")
            } else {
                format!("已是最新版本（v{current}）。")
            };
        }
        window.set_update_status(status.into());
        window.set_update_action_label(action.into());
        window.set_update_available(available);
        window.set_update_can_install(can_install);
        window.set_update_busy(busy);
    }
}
pub fn wire_callbacks(
    window: &MainWindow,
    send: fn(&Weak<MainWindow>, Request),
    updates: &UpdateController,
) {
    let weak = window.as_weak();
    window.on_mode_selected(move |index| {
        if index == 0 {
            send(&weak, Request::SetPower { on: false });
        } else {
            send(
                &weak,
                Request::SetMode {
                    mode: mode_from_i32(index),
                },
            );
        }
    });

    let weak = window.as_weak();
    window.on_brightness_changed(move |value| {
        send(
            &weak,
            Request::SetBrightness {
                brightness: value.round().clamp(0.0, 100.0) as u8,
            },
        );
    });

    let weak = window.as_weak();
    window.on_set_autostart(move |enabled| {
        update_config(&weak, |config| config.behavior.autostart = enabled);
    });
    let weak = window.as_weak();
    window.on_set_off_when_locked(move |enabled| {
        update_config(&weak, |config| config.behavior.off_when_locked = enabled);
    });
    let weak = window.as_weak();
    window.on_set_display(move |id| {
        let id = id.to_string();
        update_config(&weak, move |config| {
            config.capture.display_id = if id.is_empty() {
                None
            } else {
                Some(id.clone())
            };
        });
    });
    let weak = window.as_weak();
    window.on_set_fps(move |value| {
        update_config(&weak, move |config| {
            config.capture.target_fps = value.round().clamp(1.0, 60.0) as u8;
        });
    });
    let weak = window.as_weak();
    window.on_set_reverse(move |reverse| {
        update_config(&weak, move |config| config.layout.reverse = reverse);
    });
    let weak = window.as_weak();
    window.on_set_depth(move |value| {
        update_config(&weak, move |config| config.layout.depth_percent = value);
    });
    let weak = window.as_weak();
    window.on_audio_source_changed(move |source| {
        update_config(&weak, move |config| {
            config.audio.source = if source == 1 {
                AudioSourceKind::Microphone
            } else {
                AudioSourceKind::SystemOutput
            };
            config.audio.device_id = None;
        });
    });
    let weak = window.as_weak();
    window.on_audio_device_changed(move |id| {
        let id = id.to_string();
        update_config(&weak, move |config| {
            config.audio.device_id = if id.is_empty() {
                None
            } else {
                Some(id.clone())
            };
        });
    });
    let weak = window.as_weak();
    window.on_audio_mode_changed(move |mode| {
        let mode = match mode {
            1 => AudioMode::Pulse,
            2 => AudioMode::Flow,
            3 => AudioMode::Meter,
            _ => AudioMode::Spectrum,
        };
        update_config(&weak, move |config| config.audio.mode = mode);
    });
    let weak = window.as_weak();
    window.on_audio_palette_changed(move |palette| {
        update_config(&weak, move |config| {
            config.audio.palette = palette.clamp(0, 3) as u8
        });
    });
    let weak = window.as_weak();
    window.on_set_sensitivity(move |value| {
        update_config(&weak, move |config| config.audio.sensitivity = value);
    });
    let weak = window.as_weak();
    window.on_set_response(move |value| {
        update_config(&weak, move |config| {
            config.audio.response_ms = value.round().clamp(16.0, 2000.0) as u32;
        });
    });
    let weak = window.as_weak();
    window.on_set_mirrored(move |mirrored| {
        update_config(&weak, move |config| config.audio.mirrored = mirrored);
    });
    let weak = window.as_weak();
    window.on_set_saturation(move |value| {
        update_config(&weak, move |config| config.color.saturation = value);
    });
    let weak = window.as_weak();
    window.on_set_gamma(move |value| {
        update_config(&weak, move |config| config.color.gamma = value);
    });
    let weak = window.as_weak();
    window.on_set_smoothing(move |value| {
        update_config(&weak, move |config| config.color.smoothing_tau_ms = value);
    });
    let weak = window.as_weak();
    window.on_set_power_limit(move |enabled| {
        update_config(&weak, move |config| config.color.power_limit = enabled);
    });
    let weak = window.as_weak();
    window.on_static_color_changed(move |hex| {
        let hex = hex.to_string();
        if let Ok(color) = Rgb::from_hex(&hex) {
            send(&weak, Request::SetStaticColor { color });
        }
    });

    let weak = window.as_weak();
    window.on_set_ui_language(move |index| {
        update_config(&weak, move |config| {
            config.ui.language = match index {
                1 => UiLanguage::ZhCn,
                2 => UiLanguage::EnUs,
                _ => UiLanguage::System,
            };
        });
    });

    let weak = window.as_weak();
    window.on_schedule_add(move |kind| {
        update_config(&weak, move |config| {
            let id = format!("rule-{}", config.schedules.len() + 1);
            let minute = local_weekly_instant()
                .map(|now| now.minute_of_day())
                .unwrap_or(480);
            config.schedules.push(ScheduleRule {
                id,
                label: if kind == 1 {
                    i18n::t("同屏开启", "Screen on")
                } else {
                    i18n::t("夜间关闭", "Night off")
                },
                enabled: true,
                days: vec![0, 1, 2, 3, 4, 5, 6],
                at_minute: minute,
                action: if kind == 1 {
                    ScheduleAction::On {
                        mode: Some(Mode::Screen),
                        brightness: None,
                    }
                } else {
                    ScheduleAction::Off
                },
            });
        });
    });
    let weak = window.as_weak();
    window.on_schedule_remove(move |index| {
        update_config(&weak, move |config| {
            if index >= 0 {
                config.schedules.remove(index as usize);
            }
        });
    });
    let weak = window.as_weak();
    window.on_schedule_toggle(move |index, enabled| {
        update_config(&weak, move |config| {
            if let Some(rule) = config.schedules.get_mut(index as usize) {
                rule.enabled = enabled;
            }
        });
    });
    let weak = window.as_weak();
    window.on_schedule_shift(move |index, delta| {
        update_config(&weak, move |config| {
            if let Some(rule) = config.schedules.get_mut(index as usize) {
                let minute = i32::from(rule.at_minute) + delta;
                rule.at_minute = minute.rem_euclid(1440) as u16;
            }
        });
    });

    let weak = window.as_weak();
    window.on_set_ui_theme(move |index| {
        update_config(&weak, move |config| {
            config.ui.theme = match index {
                1 => UiTheme::Light,
                2 => UiTheme::Dark,
                _ => UiTheme::System,
            };
        });
    });

    let weak = window.as_weak();
    window.on_onboarding_finish(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_show_onboarding(false);
        }
        update_config(&weak, |config| config.ui.onboarding_done = true);
    });

    let weak = window.as_weak();
    window.on_set_auto_update(move |enabled| {
        update_config(&weak, move |config| config.update.auto_check = enabled);
    });

    window.on_uninstall_requested(move || {
        if let Some(uninstaller) = flighter_win::update::installed_uninstaller() {
            match std::process::Command::new(&uninstaller).spawn() {
                Ok(_) => eprintln!("FLighter UI: launched uninstaller"),
                Err(error) => eprintln!("FLighter UI: cannot launch uninstaller: {error}"),
            }
        }
    });

    let check_controller = updates.clone();
    window.on_check_update(move || check_controller.check_now());
    let install_controller = updates.clone();
    window.on_install_update(move || install_controller.install_now());
}

fn update_config(weak: &Weak<MainWindow>, mutate: impl FnOnce(&mut Config)) {
    let Some(ui) = weak.upgrade() else { return };
    let Some(client) = crate::connect_retry(12, 25) else {
        set_disconnected(&ui);
        return;
    };
    let Ok(Response::State { state, .. }) = client.request(&Request::GetState) else {
        eprintln!("config update could not read current state");
        return;
    };
    let mut config = state.config.clone();
    mutate(&mut config);
    config.normalize();
    match client.request(&Request::UpdateConfig { config }) {
        Ok(Response::State { state, notice }) => {
            let ui_state = UiState::from_snapshot(&state, notice);
            apply_state(&ui, &ui_state);
        }
        Ok(Response::Error { message }) => eprintln!("update rejected: {message}"),
        Err(error) => eprintln!("update failed: {error}"),
    }
}
