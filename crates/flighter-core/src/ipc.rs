//! Local IPC message types shared by the daemon and the UI.
//!
//! Messages are exchanged as length-prefixed JSON over a current-user-only
//! named pipe. The UI polls StateSnapshot while visible and sends explicit
//! commands; the daemon remains the only writer of configuration and hardware.

use serde::{Deserialize, Serialize};

use crate::color::Rgb;
use crate::config::Config;
use crate::model::{AudioSourceKind, Mode};

pub const IPC_PROTOCOL_VERSION: u32 = 1;
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

/// Request sent by the UI to the daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Hello { protocol: u32 },
    GetState,
    SetPower { on: bool },
    SetMode { mode: Mode },
    SetBrightness { brightness: u8 },
    SetStaticColor { color: Rgb },
    UpdateConfig { config: Config },
}

/// Physical device summary shown to the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSnapshot {
    pub connected: bool,
    pub mock: bool,
    pub model: String,
    pub firmware: String,
    pub led_count: u16,
    pub label: String,
}

impl Default for DeviceSnapshot {
    fn default() -> Self {
        Self {
            connected: false,
            mock: false,
            model: String::new(),
            firmware: String::new(),
            led_count: 63,
            label: "DX-Light / Quiklight".into(),
        }
    }
}

/// Runtime health and effective output state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RuntimeSnapshot {
    pub actual_power: bool,
    pub actual_mode: Mode,
    pub capture_active: bool,
    pub audio_active: bool,
    pub stream_fps: f32,
    pub frames_sent: u64,
    pub dropped_frames: u64,
    pub last_error: Option<String>,
    pub locked: bool,
    pub suspended: bool,
    pub active_schedule_rule: Option<String>,
    pub schedule_next_minutes: Option<u32>,
    pub requested_mode: Mode,
    pub capture_backend: Option<String>,
    pub audio_device: Option<String>,
    pub audio_no_signal: bool,
}

impl Default for RuntimeSnapshot {
    fn default() -> Self {
        Self {
            actual_power: false,
            actual_mode: Mode::Off,
            capture_active: false,
            audio_active: false,
            stream_fps: 0.0,
            frames_sent: 0,
            dropped_frames: 0,
            last_error: None,
            locked: false,
            suspended: false,
            active_schedule_rule: None,
            schedule_next_minutes: None,
            requested_mode: Mode::Off,
            capture_backend: None,
            audio_device: None,
            audio_no_signal: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayOption {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDeviceOption {
    pub id: String,
    pub name: String,
    pub kind: AudioSourceKind,
    pub is_default: bool,
}

/// Full state returned for every successful request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateSnapshot {
    pub protocol: u32,
    pub app_version: String,
    pub revision: u64,
    pub config: Config,
    pub device: DeviceSnapshot,
    pub runtime: RuntimeSnapshot,
    pub displays: Vec<DisplayOption>,
    pub audio_devices: Vec<AudioDeviceOption>,
    pub autostart_enabled: bool,
    #[serde(default)]
    pub config_notice: Option<String>,
    #[serde(default)]
    pub live_leds: Vec<Rgb>,
}

impl StateSnapshot {
    #[must_use]
    pub fn empty() -> Self {
        Self {
            protocol: IPC_PROTOCOL_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            revision: 0,
            config: Config::default(),
            device: DeviceSnapshot::default(),
            runtime: RuntimeSnapshot::default(),
            displays: Vec::new(),
            audio_devices: Vec::new(),
            autostart_enabled: false,
            config_notice: None,
            live_leds: Vec::new(),
        }
    }

    /// Copy the desired state fields from the current config for display.
    pub fn refresh_requested(&mut self, off_when_locked: bool) {
        self.runtime.requested_mode = if !self.config.power
            || self.config.mode == Mode::Off
            || self.runtime.suspended
            || (self.runtime.locked && off_when_locked)
        {
            Mode::Off
        } else {
            self.config.mode
        };
    }
}

/// Response from the daemon. Every success carries the latest state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    State {
        state: Box<StateSnapshot>,
        notice: Option<String>,
    },
    Error {
        message: String,
    },
}

impl Response {
    #[must_use]
    pub fn state(state: StateSnapshot) -> Self {
        Self::State {
            state: Box::new(state),
            notice: None,
        }
    }

    #[must_use]
    pub fn state_with_notice(state: StateSnapshot, notice: impl Into<String>) -> Self {
        Self::State {
            state: Box::new(state),
            notice: Some(notice.into()),
        }
    }

    #[must_use]
    pub fn error(message: impl Into<String>) -> Self {
        Self::Error {
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::{ScheduleAction, ScheduleRule};

    #[test]
    fn requests_roundtrip_as_tagged_json() {
        let requests = [
            Request::Hello {
                protocol: IPC_PROTOCOL_VERSION,
            },
            Request::GetState,
            Request::SetPower { on: true },
            Request::SetMode { mode: Mode::Screen },
            Request::SetBrightness { brightness: 70 },
            Request::SetStaticColor {
                color: Rgb::new(255, 106, 0),
            },
        ];
        for request in requests {
            let json = serde_json::to_string(&request).unwrap();
            let parsed: Request = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed, request);
        }
        let mode_json = serde_json::to_string(&Request::SetMode { mode: Mode::Audio }).unwrap();
        assert_eq!(mode_json, "{\"type\":\"set_mode\",\"mode\":\"audio\"}");
    }

    #[test]
    fn state_snapshot_roundtrips_and_refresh_resolves_power() {
        let mut state = StateSnapshot::empty();
        state.config.power = true;
        state.config.mode = Mode::Screen;
        state.runtime.locked = true;
        state.refresh_requested(true);
        assert_eq!(state.runtime.requested_mode, Mode::Off);
        state.refresh_requested(false);
        assert_eq!(state.runtime.requested_mode, Mode::Screen);
        state.refresh_requested(true);
        state.runtime.locked = false;
        state.refresh_requested(true);
        assert_eq!(state.runtime.requested_mode, Mode::Screen);

        state.config.schedules.push(ScheduleRule {
            id: "r1".into(),
            label: "Morning".into(),
            enabled: true,
            days: vec![0],
            at_minute: 480,
            action: ScheduleAction::On {
                mode: Some(Mode::Screen),
                brightness: Some(60),
            },
        });
        let json = serde_json::to_string(&Response::state(state.clone())).unwrap();
        let parsed: Response = serde_json::from_str(&json).unwrap();
        match parsed {
            Response::State {
                state: parsed_state,
                notice,
            } => {
                assert!(notice.is_none());
                assert_eq!(*parsed_state, state);
            }
            Response::Error { .. } => panic!("expected state response"),
        }
    }

    #[test]
    fn update_config_request_carries_full_config() {
        let config = Config {
            brightness: 33,
            ..Config::default()
        };
        let request = Request::UpdateConfig {
            config: config.clone(),
        };
        let json = serde_json::to_string(&request).unwrap();
        let parsed: Request = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, request);
    }
}
