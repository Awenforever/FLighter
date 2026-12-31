//! Versioned, forward-tolerant configuration schema and normalization.
//!
//! Every persisted struct carries #[serde(default)] so adding or renaming a
//! field cannot silently reset the whole configuration. Loading rejects files
//! written by a newer schema; the daemon will fall back to the last good copy.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::color::{ColorConfig, Rgb};
use crate::layout::LayoutConfig;
use crate::model::{AudioMode, AudioSourceKind, Mode};
use crate::schedule::ScheduleRule;

pub const CURRENT_SCHEMA_VERSION: u32 = 1;

/// How screen-sync colours are packed into SC frames.
///
/// Hardware probing on firmware 1.9.4 (model 000603, 63 LEDs) confirmed that
/// the controller accepts SC frames with five-byte section groups
/// (`[start, R, G, B, end]`). Per-LED RGB payloads were rejected by the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SyncEncoding {
    PerLedRgb,
    #[default]
    Sections,
}

/// HDR handling preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HdrMode {
    #[default]
    Auto,
    Sdr,
    Hdr,
}

/// UI language preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiLanguage {
    #[default]
    System,
    ZhCn,
    EnUs,
}

/// UI colour theme preference. `System` follows the Windows app theme
/// (`AppsUseLightTheme`); `Light` and `Dark` are explicit overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiTheme {
    #[default]
    System,
    Light,
    Dark,
}

/// Screen-capture behaviour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureConfig {
    /// Stable monitor identifier chosen by the user; None means primary.
    pub display_id: Option<String>,
    pub target_fps: u8,
    pub sync_encoding: SyncEncoding,
    pub max_sections: u8,
    pub ignore_black_bars: bool,
    pub hdr: HdrMode,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            display_id: None,
            target_fps: 30,
            sync_encoding: SyncEncoding::Sections,
            max_sections: 32,
            ignore_black_bars: true,
            hdr: HdrMode::Auto,
        }
    }
}

impl CaptureConfig {
    pub fn normalize(&mut self) {
        self.target_fps = self.target_fps.clamp(1, 60);
        self.max_sections = self.max_sections.clamp(1, 49);
        if self
            .display_id
            .as_deref()
            .is_some_and(|id| id.trim().is_empty())
        {
            self.display_id = None;
        }
    }
}

/// Audio-reactive mode settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub source: AudioSourceKind,
    pub device_id: Option<String>,
    pub mode: AudioMode,
    pub sensitivity: f32,
    pub response_ms: u32,
    pub palette: u8,
    pub mirrored: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            source: AudioSourceKind::SystemOutput,
            device_id: None,
            mode: AudioMode::Spectrum,
            sensitivity: 1.0,
            response_ms: 120,
            palette: 0,
            mirrored: true,
        }
    }
}

impl AudioConfig {
    pub fn normalize(&mut self) {
        self.sensitivity = if self.sensitivity.is_finite() {
            self.sensitivity.clamp(0.25, 4.0)
        } else {
            1.0
        };
        self.response_ms = self.response_ms.clamp(16, 2000);
        self.palette %= AudioMode::COUNT as u8;
        if self
            .device_id
            .as_deref()
            .is_some_and(|id| id.trim().is_empty())
        {
            self.device_id = None;
        }
    }
}

/// Startup and power lifecycle behaviour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BehaviorConfig {
    pub autostart: bool,
    pub off_when_locked: bool,
}

impl Default for BehaviorConfig {
    fn default() -> Self {
        Self {
            autostart: false,
            off_when_locked: true,
        }
    }
}

/// UI preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub language: UiLanguage,
    pub theme: UiTheme,
    /// Whether the first-run welcome/onboarding overlay has been completed.
    /// Old configs that predate onboarding are treated as already done.
    pub onboarding_done: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            language: UiLanguage::System,
            theme: UiTheme::System,
            onboarding_done: false,
        }
    }
}

/// Update-check preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateConfig {
    /// Check GitHub Releases once in the background after startup. The only
    /// network access FLighter makes; disable for a fully offline install.
    pub auto_check: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self { auto_check: true }
    }
}

/// Complete persisted configuration. The daemon is the only writer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub schema_version: u32,
    pub power: bool,
    pub mode: Mode,
    pub brightness: u8,
    pub static_color: Rgb,
    pub layout: LayoutConfig,
    pub capture: CaptureConfig,
    pub color: ColorConfig,
    pub audio: AudioConfig,
    pub schedules: Vec<ScheduleRule>,
    pub behavior: BehaviorConfig,
    pub ui: UiConfig,
    pub update: UpdateConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            power: false,
            mode: Mode::Off,
            brightness: 60,
            static_color: Rgb::new(255, 180, 110),
            layout: LayoutConfig::default(),
            capture: CaptureConfig::default(),
            color: ColorConfig::default(),
            audio: AudioConfig::default(),
            schedules: Vec::new(),
            behavior: BehaviorConfig::default(),
            ui: UiConfig::default(),
            update: UpdateConfig::default(),
        }
    }
}

impl Config {
    /// Clamp all values into safe ranges and repair cross-field invariants.
    pub fn normalize(&mut self) {
        self.schema_version = CURRENT_SCHEMA_VERSION;
        self.brightness = self.brightness.min(100);
        if self.mode == Mode::Off {
            self.power = false;
        }
        self.layout.normalize();
        self.capture.normalize();
        self.color.normalize();
        self.audio.normalize();
        if self.schedules.len() > 64 {
            self.schedules.truncate(64);
        }
        for (index, rule) in self.schedules.iter_mut().enumerate() {
            rule.normalize(index);
        }
    }

    /// Parse JSON, reject future schemas and normalize the result.
    pub fn from_json(json: &str) -> Result<Self, ConfigLoadError> {
        let value: serde_json::Value = serde_json::from_str(json)?;
        let version = value
            .get("schema_version")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(u64::from(CURRENT_SCHEMA_VERSION));
        if version > u64::from(CURRENT_SCHEMA_VERSION) {
            return Err(ConfigLoadError::FutureSchema(version));
        }
        // Configs written before onboarding existed lack this key; treat them
        // as already onboarded rather than showing the first-run overlay.
        let legacy_onboarding = value
            .get("ui")
            .and_then(|ui| ui.get("onboarding_done"))
            .is_none();
        let mut config: Self = serde_json::from_value(value)?;
        if legacy_onboarding {
            config.ui.onboarding_done = true;
        }
        config.normalize();
        Ok(config)
    }

    /// Serialize deterministically as pretty JSON with a trailing newline.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        let mut json = serde_json::to_string_pretty(self)?;
        json.push('\n');
        Ok(json)
    }
}

/// Reasons loading a configuration can fail.
#[derive(Debug)]
pub enum ConfigLoadError {
    Json(serde_json::Error),
    FutureSchema(u64),
}

impl fmt::Display for ConfigLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(error) => write!(f, "invalid configuration JSON: {error}"),
            Self::FutureSchema(version) => {
                write!(
                    f,
                    "configuration schema {version} is newer than supported schema {CURRENT_SCHEMA_VERSION}"
                )
            }
        }
    }
}

impl std::error::Error for ConfigLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Json(error) => Some(error),
            Self::FutureSchema(_) => None,
        }
    }
}

impl From<serde_json::Error> for ConfigLoadError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::ScheduleAction;

    #[test]
    fn default_config_is_safe_and_roundtrips() {
        let config = Config::default();
        assert!(!config.power);
        assert_eq!(config.mode, Mode::Off);
        assert!(config.color.power_limit);
        assert!(config.behavior.off_when_locked);
        assert!(!config.behavior.autostart);
        assert_eq!(config.ui.theme, UiTheme::System);
        assert!(!config.ui.onboarding_done);
        assert!(config.update.auto_check);
        let json = config.to_json_pretty().unwrap();
        let parsed = Config::from_json(&json).unwrap();
        assert_eq!(parsed, config);
        assert!(json.ends_with('\n'));
    }

    #[test]
    fn partial_json_keeps_existing_sections_and_defaults_missing_fields() {
        let json = r##"{
            "schema_version": 1,
            "power": true,
            "mode": "screen",
            "brightness": 42,
            "static_color": "#123456",
            "layout": { "auto": false, "left": 10, "top": 20, "right": 10, "bottom": 0 },
            "audio": { "palette": 2 },
            "capture": { "target_fps": 45 },
            "future_unknown_field": { "ignored": true }
        }"##;
        let config = Config::from_json(json).unwrap();
        assert!(config.power);
        assert_eq!(config.mode, Mode::Screen);
        assert_eq!(config.brightness, 42);
        assert_eq!(config.static_color, Rgb::new(0x12, 0x34, 0x56));
        assert!(!config.layout.auto);
        assert_eq!(config.layout.left, 10);
        assert_eq!(config.layout.depth_percent, 12.0);
        assert_eq!(config.audio.palette, 2);
        assert_eq!(config.audio.source, AudioSourceKind::SystemOutput);
        assert_eq!(config.capture.target_fps, 45);
        assert_eq!(config.capture.sync_encoding, SyncEncoding::Sections);
        assert_eq!(config.capture.max_sections, 32);
        assert!(config.color.power_limit);
        // Configs written before onboarding/theme existed are treated as
        // already onboarded and keep the default system theme / auto-update.
        assert!(config.ui.onboarding_done);
        assert_eq!(config.ui.theme, UiTheme::System);
        assert!(config.update.auto_check);
    }

    #[test]
    fn theme_language_and_update_settings_roundtrip() {
        let mut config = Config::default();
        config.ui.theme = UiTheme::Light;
        config.ui.language = UiLanguage::EnUs;
        config.ui.onboarding_done = true;
        config.update.auto_check = false;
        let json = config.to_json_pretty().unwrap();
        let parsed = Config::from_json(&json).unwrap();
        assert_eq!(parsed.ui.theme, UiTheme::Light);
        assert_eq!(parsed.ui.language, UiLanguage::EnUs);
        assert!(parsed.ui.onboarding_done);
        assert!(!parsed.update.auto_check);
    }

    #[test]
    fn legacy_ui_section_without_theme_still_loads() {
        let config = Config::from_json(r##"{"ui": {"language": "zh_cn"}}"##).unwrap();
        assert_eq!(config.ui.language, UiLanguage::ZhCn);
        assert_eq!(config.ui.theme, UiTheme::System);
        assert!(config.ui.onboarding_done);
    }

    #[test]
    fn missing_schema_field_defaults_to_current_version() {
        let config = Config::from_json(r##"{"brightness": 55}"##).unwrap();
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(config.brightness, 55);
        assert_eq!(config.mode, Mode::Off);
    }

    #[test]
    fn mode_off_always_clears_power() {
        let config = Config::from_json(r##"{"power": true, "mode": "off"}"##).unwrap();
        assert!(!config.power);
    }

    #[test]
    fn future_schema_is_rejected() {
        let error = Config::from_json(r##"{"schema_version": 99}"##).unwrap_err();
        assert!(matches!(error, ConfigLoadError::FutureSchema(99)));
    }

    #[test]
    fn malformed_colour_and_json_are_rejected() {
        assert!(Config::from_json(r##"{"static_color": "not-a-colour"}"##).is_err());
        assert!(Config::from_json("{not json").is_err());
        assert!(Config::from_json(r##"{"brightness": "bright"}"##).is_err());
    }

    #[test]
    fn normalization_clamps_and_repairs_fields() {
        let mut config = Config {
            brightness: 250,
            ..Config::default()
        };
        config.capture.target_fps = 0;
        config.capture.max_sections = 200;
        config.capture.display_id = Some("   ".into());
        config.audio.sensitivity = f32::NAN;
        config.audio.response_ms = 5;
        config.audio.palette = 9;
        config.color.saturation = 99.0;
        config.color.gamma = 0.0;
        config.color.white_balance = [0.0, 99.0, f32::INFINITY];
        config.layout.depth_percent = 99.0;
        config.layout.auto = false;
        config.layout.left = 0;
        config.layout.top = 0;
        config.layout.right = 0;
        config.layout.bottom = 0;
        config.schedules.push(ScheduleRule {
            days: vec![6, 0, 6, 7],
            at_minute: 2400,
            action: ScheduleAction::On {
                mode: Some(Mode::Screen),
                brightness: Some(200),
            },
            ..ScheduleRule::default()
        });
        config.normalize();
        assert_eq!(config.brightness, 100);
        assert_eq!(config.capture.target_fps, 1);
        assert_eq!(config.capture.max_sections, 49);
        assert_eq!(config.capture.display_id, None);
        assert_eq!(config.audio.sensitivity, 1.0);
        assert_eq!(config.audio.response_ms, 16);
        assert_eq!(config.audio.palette, 1);
        assert_eq!(config.color.saturation, 2.0);
        assert_eq!(config.color.gamma, 0.5);
        assert_eq!(config.color.white_balance, [0.25, 4.0, 1.0]);
        assert_eq!(config.layout.depth_percent, 45.0);
        assert!(config.layout.auto);
        let rule = &config.schedules[0];
        assert_eq!(rule.id, "rule-1");
        assert_eq!(rule.days, vec![0, 6]);
        assert_eq!(rule.at_minute, 1439);
        assert_eq!(
            rule.action,
            ScheduleAction::On {
                mode: Some(Mode::Screen),
                brightness: Some(100)
            }
        );
    }

    #[test]
    fn schedule_actions_roundtrip_as_tagged_json() {
        let action = ScheduleAction::On {
            mode: Some(Mode::Audio),
            brightness: None,
        };
        let json = serde_json::to_string(&action).unwrap();
        assert_eq!(json, r##"{"kind":"on","mode":"audio"}"##);
        let parsed: ScheduleAction = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, action);
        let off: ScheduleAction = serde_json::from_str(r##"{"kind":"off"}"##).unwrap();
        assert_eq!(off, ScheduleAction::Off);
    }
}
