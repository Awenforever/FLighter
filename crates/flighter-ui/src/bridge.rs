//! Projection from IPC StateSnapshot to the Slint UI properties and callbacks.

use flighter_core::color::Rgb;
use flighter_core::config::Config;
use flighter_core::ipc::{Request, Response, StateSnapshot};
use flighter_core::model::{AudioMode, AudioSourceKind, Mode};
use flighter_core::schedule::{ScheduleAction, ScheduleRule};
use flighter_win::time::local_weekly_instant;
use slint::{Color, ComponentHandle, ModelRc, VecModel, Weak};

use crate::{ChoiceRow, LedDot, MainWindow, ScheduleRow, mode_from_i32};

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

fn slint_color(color: Rgb) -> Color {
    Color::from_rgb_u8(color.r, color.g, color.b)
}

pub fn apply_state(window: &MainWindow, state: &UiState) {
    let snapshot = &state.snapshot;
    let config = &snapshot.config;
    let runtime = &snapshot.runtime;

    window.set_connected(snapshot.device.connected);
    window.set_connection_text(
        (if snapshot.device.connected {
            if snapshot.device.mock {
                "已连接".to_string()
            } else {
                format!("已连接 · {} LED", snapshot.device.led_count)
            }
        } else if runtime.suspended {
            "系统已挂起".to_string()
        } else {
            "灯带未连接".to_string()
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
    window.set_device_text(
        (if snapshot.device.mock {
            format!("模拟设备 · 型号 {model} · 固件 {firmware}")
        } else {
            format!("{} · 型号 {model} · 固件 {firmware}", snapshot.device.label)
        })
        .into(),
    );
    window.set_runtime_text(
        format!(
            "实际输出 {:?} · {} fps · 已发送 {} 帧 · 丢弃 {} · 采集 {} · 拾音 {}{}",
            runtime.actual_mode,
            runtime.stream_fps,
            runtime.frames_sent,
            runtime.dropped_frames,
            runtime.capture_active,
            runtime.audio_active,
            runtime
                .capture_backend
                .as_deref()
                .map(|value| format!(" · {value}"))
                .unwrap_or_default()
        )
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
        .unwrap_or_else(|| "无即将到来的边界".into());
    window.set_schedule_text(
        format!(
            "{} · 下一次变化 {}{}",
            runtime
                .active_schedule_rule
                .clone()
                .unwrap_or_else(|| "当前无生效规则".into()),
            next,
            if runtime.locked { " · 已锁屏" } else { "" }
        )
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
                "主显示器".into()
            } else {
                "扩展显示器".into()
            },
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
                "系统默认".into()
            } else {
                "可用".into()
            },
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
    window.set_connection_text("后台未运行".into());
    window.set_live(false);
    window.set_power(false);
    window.set_mode(0);
    window.set_headline("后台引擎未运行".into());
    window.set_subline("请先启动 FLighter 后台；灯光状态仍保存在本地".into());
    window.set_hero_status("离线".into());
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
            "系统已挂起".into(),
            "唤醒后会核对日程并重新连接灯带".into(),
            "挂起".into(),
        );
    }
    if !state.device.connected {
        return (
            "WAITING FOR LIGHT",
            "等待灯带".into(),
            "后台会自动重试连接；已有设置不会丢失".into(),
            "未连接".into(),
        );
    }
    if runtime.locked && config.behavior.off_when_locked {
        return (
            "LOCKED",
            "已锁屏".into(),
            "解锁后恢复之前的模式与亮度".into(),
            "锁屏熄灭".into(),
        );
    }
    match runtime.actual_mode {
        Mode::Off => (
            "LIVE LIGHT",
            "灯光已关闭".into(),
            "从下方选择一种光，或调整亮度重新点亮".into(),
            "未点亮".into(),
        ),
        Mode::Screen => {
            let fps = runtime.stream_fps.round() as i32;
            let (subline, status) = if !runtime.capture_active {
                ("正在建立桌面采集…".to_string(), "准备中".to_string())
            } else if fps >= 1 {
                (format!("桌面实时取色 · 约 {fps} fps"), "运行中".to_string())
            } else {
                (
                    "桌面实时取色 · 等待画面变化".to_string(),
                    "已就绪".to_string(),
                )
            };
            ("SCREEN SYNC", "跟随屏幕".into(), subline, status)
        }
        Mode::Audio => (
            "AUDIO REACTIVE",
            match config.audio.mode {
                AudioMode::Spectrum => "频谱".to_string(),
                AudioMode::Pulse => "律动".to_string(),
                AudioMode::Flow => "流动".to_string(),
                AudioMode::Meter => "电平".to_string(),
            },
            format!(
                "{}{}",
                runtime
                    .audio_device
                    .clone()
                    .unwrap_or_else(|| "正在打开拾音设备".into()),
                if runtime.audio_no_signal {
                    " · 安静中"
                } else {
                    ""
                }
            ),
            if runtime.audio_active {
                "拾音中".into()
            } else {
                "准备中".into()
            },
        ),
        Mode::Static => (
            "STATIC COLOR",
            config.static_color.to_hex(),
            format!("亮度 {}% · 从下方色点直接更换颜色", config.brightness),
            "稳定输出".into(),
        ),
    }
}

fn schedule_row(index: usize, rule: &ScheduleRule) -> ScheduleRow {
    let days = if rule.days.len() == 7 {
        "每天".to_string()
    } else if rule.days.is_empty() {
        "未选日期".to_string()
    } else {
        rule.days
            .iter()
            .map(|day| ["一", "二", "三", "四", "五", "六", "日"][usize::from(*day).min(6)])
            .collect::<Vec<_>>()
            .join(" ")
    };
    let action = match &rule.action {
        ScheduleAction::Off => "关闭".to_string(),
        ScheduleAction::On { mode, brightness } => {
            let name = match mode {
                Some(Mode::Screen) => "同屏",
                Some(Mode::Audio) => "拾音",
                Some(Mode::Static) | None => "静态",
                Some(Mode::Off) => "关闭",
            };
            match brightness {
                Some(level) => format!("{name} · {level}%"),
                None => name.to_string(),
            }
        }
    };
    ScheduleRow {
        index: index as i32,
        title: if rule.label.trim().is_empty() {
            format!("日程 {}", index + 1).into()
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
    if minutes < 60 {
        format!("{minutes} 分钟后")
    } else if minutes < 1440 {
        format!("{} 小时 {} 分钟后", minutes / 60, minutes % 60)
    } else {
        format!("{} 天 {} 小时后", minutes / 1440, (minutes % 1440) / 60)
    }
}

/// Wire the Slint callbacks to daemon requests. Configuration callbacks send a
/// full normalized Config via UpdateConfig; the daemon is the only writer.
pub fn wire_callbacks(window: &MainWindow, send: fn(&Weak<MainWindow>, Request)) {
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
    window.on_schedule_add(move |kind| {
        update_config(&weak, move |config| {
            let id = format!("rule-{}", config.schedules.len() + 1);
            let minute = local_weekly_instant()
                .map(|now| now.minute_of_day())
                .unwrap_or(480);
            config.schedules.push(ScheduleRule {
                id,
                label: if kind == 1 {
                    "同屏开启".into()
                } else {
                    "夜间关闭".into()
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
