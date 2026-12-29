//! Shared mode names and the pure desired-output resolver.

use serde::{Deserialize, Serialize};

use crate::color::Rgb;

/// Top-level lighting mode. Off is normally represented by power=false while
/// mode remembers the last active mode, so turning the light back on resumes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Off,
    Static,
    Screen,
    Audio,
}

impl Mode {
    #[must_use]
    pub const fn requires_stream(self) -> bool {
        matches!(self, Self::Screen | Self::Audio)
    }
}

/// Where audio reaction samples come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioSourceKind {
    #[default]
    SystemOutput,
    Microphone,
}

/// Available audio-reactive styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioMode {
    #[default]
    Spectrum,
    Pulse,
    Flow,
    Meter,
}

impl AudioMode {
    pub const COUNT: usize = 4;

    #[must_use]
    pub const fn from_index(index: usize) -> Self {
        match index % Self::COUNT {
            0 => Self::Spectrum,
            1 => Self::Pulse,
            2 => Self::Flow,
            _ => Self::Meter,
        }
    }
}

/// Runtime conditions that temporarily override the persisted desired state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RuntimeConstraints {
    pub locked: bool,
    pub suspended: bool,
}

/// What the engine should currently emit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestedOutput {
    Off,
    Static(Rgb),
    Screen,
    Audio,
}

/// Resolve the requested output from the desired state and lifecycle flags.
///
/// Locking or suspending only suppresses output physically; the persisted power
/// and mode are left untouched so unlocking/resuming restores them.
#[must_use]
pub fn resolve_requested_output(
    power: bool,
    mode: Mode,
    static_color: Rgb,
    off_when_locked: bool,
    constraints: RuntimeConstraints,
) -> RequestedOutput {
    if !power || mode == Mode::Off || constraints.suspended {
        return RequestedOutput::Off;
    }
    if constraints.locked && off_when_locked {
        return RequestedOutput::Off;
    }
    match mode {
        Mode::Off => RequestedOutput::Off,
        Mode::Static => RequestedOutput::Static(static_color),
        Mode::Screen => RequestedOutput::Screen,
        Mode::Audio => RequestedOutput::Audio,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AMBER: Rgb = Rgb::new(255, 180, 110);

    #[test]
    fn power_and_mode_produce_expected_output() {
        let none = RuntimeConstraints::default();
        assert_eq!(
            resolve_requested_output(false, Mode::Screen, AMBER, true, none),
            RequestedOutput::Off
        );
        assert_eq!(
            resolve_requested_output(true, Mode::Off, AMBER, true, none),
            RequestedOutput::Off
        );
        assert_eq!(
            resolve_requested_output(true, Mode::Static, AMBER, true, none),
            RequestedOutput::Static(AMBER)
        );
        assert_eq!(
            resolve_requested_output(true, Mode::Screen, AMBER, true, none),
            RequestedOutput::Screen
        );
        assert_eq!(
            resolve_requested_output(true, Mode::Audio, AMBER, true, none),
            RequestedOutput::Audio
        );
    }

    #[test]
    fn lock_suppression_respects_the_setting() {
        let locked = RuntimeConstraints {
            locked: true,
            suspended: false,
        };
        assert_eq!(
            resolve_requested_output(true, Mode::Screen, AMBER, true, locked),
            RequestedOutput::Off
        );
        assert_eq!(
            resolve_requested_output(true, Mode::Screen, AMBER, false, locked),
            RequestedOutput::Screen
        );
    }

    #[test]
    fn suspend_always_suppresses_output_but_keeps_desired_state() {
        let suspended = RuntimeConstraints {
            locked: false,
            suspended: true,
        };
        assert_eq!(
            resolve_requested_output(true, Mode::Audio, AMBER, true, suspended),
            RequestedOutput::Off
        );
        assert_eq!(
            resolve_requested_output(
                true,
                Mode::Audio,
                AMBER,
                true,
                RuntimeConstraints::default()
            ),
            RequestedOutput::Audio
        );
    }

    #[test]
    fn audio_mode_index_wraps() {
        assert_eq!(AudioMode::from_index(0), AudioMode::Spectrum);
        assert_eq!(AudioMode::from_index(3), AudioMode::Meter);
        assert_eq!(AudioMode::from_index(4), AudioMode::Spectrum);
    }
}
