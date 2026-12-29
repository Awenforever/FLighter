//! Weekly local-time schedules evaluated without replaying missed events.
//!
//! A rule fires at a local weekday and minute. Given "now", the active action is
//! the most recent occurrence within the last seven days, so after sleep or
//! shutdown FLighter converges directly to the state implied by the current
//! time. The next boundary is reported for the daemon to wake on.

use serde::{Deserialize, Serialize};

use crate::model::Mode;

pub const MINUTES_PER_DAY: u16 = 1440;
pub const MINUTES_PER_WEEK: u32 = 10_080;

/// Action applied when a rule fires.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScheduleAction {
    #[default]
    Off,
    On {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<Mode>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        brightness: Option<u8>,
    },
}

/// One weekly rule. Weekdays are 0=Monday through 6=Sunday.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScheduleRule {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub days: Vec<u8>,
    pub at_minute: u16,
    pub action: ScheduleAction,
}

impl Default for ScheduleRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            enabled: false,
            days: Vec::new(),
            at_minute: 0,
            action: ScheduleAction::Off,
        }
    }
}

impl ScheduleRule {
    /// Make the rule safe to persist and evaluate.
    pub fn normalize(&mut self, index: usize) {
        if self.id.trim().is_empty() {
            self.id = format!("rule-{}", index + 1);
        }
        self.days.retain(|day| *day <= 6);
        self.days.sort_unstable();
        self.days.dedup();
        self.at_minute = self.at_minute.min(MINUTES_PER_DAY - 1);
        if let ScheduleAction::On {
            brightness: Some(level),
            ..
        } = &mut self.action
        {
            *level = (*level).min(100);
        }
    }
}

/// A local wall-clock instant expressed as weekday (0=Monday..6=Sunday) and
/// minute of day (0..1439). The daemon obtains it from Windows local time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeeklyInstant {
    weekday: u8,
    minute_of_day: u16,
}

impl WeeklyInstant {
    #[must_use]
    pub fn new(weekday: u8, minute_of_day: u16) -> Option<Self> {
        (weekday <= 6 && minute_of_day < MINUTES_PER_DAY).then_some(Self {
            weekday,
            minute_of_day,
        })
    }

    /// Convert Windows SYSTEMTIME-style weekday (0=Sunday..6=Saturday).
    #[must_use]
    pub fn from_sunday_zero(sunday_zero_weekday: u8, minute_of_day: u16) -> Option<Self> {
        let weekday = (sunday_zero_weekday + 6) % 7;
        Self::new(weekday, minute_of_day)
    }

    #[must_use]
    pub fn weekday(self) -> u8 {
        self.weekday
    }

    #[must_use]
    pub fn minute_of_day(self) -> u16 {
        self.minute_of_day
    }

    #[must_use]
    pub fn minute_of_week(self) -> u32 {
        u32::from(self.weekday) * u32::from(MINUTES_PER_DAY) + u32::from(self.minute_of_day)
    }
}

/// Result of evaluating all enabled rules for a given instant.
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleResolution {
    pub active: Option<ScheduleAction>,
    pub active_rule_id: Option<String>,
    pub active_rule_label: Option<String>,
    /// Minutes until the next strictly future rule occurrence (1..=10080).
    pub next_change_minutes: Option<u32>,
}

/// Evaluate the schedule. Invalid weekdays and out-of-range minutes are ignored.
#[must_use]
pub fn resolve(rules: &[ScheduleRule], now: WeeklyInstant) -> ScheduleResolution {
    let now_mow = i64::from(now.minute_of_week());
    let week = i64::from(MINUTES_PER_WEEK);
    let mut latest: Option<(u32, usize, &ScheduleRule)> = None;
    let mut next_change: Option<u32> = None;

    for (index, rule) in rules.iter().enumerate() {
        if !rule.enabled || rule.at_minute >= MINUTES_PER_DAY {
            continue;
        }
        for &day in &rule.days {
            if day > 6 {
                continue;
            }
            let occurrence =
                i64::from(day) * i64::from(MINUTES_PER_DAY) + i64::from(rule.at_minute);
            let elapsed = (now_mow - occurrence).rem_euclid(week) as u32;
            let newer = match latest {
                None => true,
                Some((delta, previous_index, _)) => {
                    elapsed < delta || (elapsed == delta && index >= previous_index)
                }
            };
            if newer {
                latest = Some((elapsed, index, rule));
            }

            let mut until = (occurrence - now_mow).rem_euclid(week) as u32;
            if until == 0 {
                until = MINUTES_PER_WEEK;
            }
            if next_change.is_none_or(|current| until < current) {
                next_change = Some(until);
            }
        }
    }

    match latest {
        Some((_, _, rule)) => ScheduleResolution {
            active: Some(rule.action.clone()),
            active_rule_id: Some(rule.id.clone()),
            active_rule_label: Some(rule.label.clone()),
            next_change_minutes: next_change,
        },
        None => ScheduleResolution {
            active: None,
            active_rule_id: None,
            active_rule_label: None,
            next_change_minutes: None,
        },
    }
}

/// Apply a resolved action to a desired state. Keeping the current mode or
/// brightness is supported when the rule leaves those fields unset. Turning on
/// without a prior active mode falls back to Static so the strip has a visible
/// defined state.
pub fn apply_action(
    action: &ScheduleAction,
    power: &mut bool,
    mode: &mut Mode,
    brightness: &mut u8,
) {
    match action {
        ScheduleAction::Off => {
            *power = false;
        }
        ScheduleAction::On {
            mode: requested_mode,
            brightness: requested_brightness,
        } => {
            match requested_mode {
                Some(Mode::Off) => {
                    *power = false;
                    return;
                }
                Some(value) => {
                    *mode = *value;
                }
                None => {
                    if *mode == Mode::Off {
                        *mode = Mode::Static;
                    }
                }
            }
            if let Some(level) = requested_brightness {
                *brightness = (*level).min(100);
            }
            *power = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(mode: Mode, brightness: u8, day: u8, at_minute: u16) -> ScheduleRule {
        ScheduleRule {
            id: format!("on-{day}-{at_minute}"),
            label: "morning".into(),
            enabled: true,
            days: vec![day],
            at_minute,
            action: ScheduleAction::On {
                mode: Some(mode),
                brightness: Some(brightness),
            },
        }
    }

    fn off(day: u8, at_minute: u16) -> ScheduleRule {
        ScheduleRule {
            id: format!("off-{day}-{at_minute}"),
            label: "night".into(),
            enabled: true,
            days: vec![day],
            at_minute,
            action: ScheduleAction::Off,
        }
    }

    #[test]
    fn weekday_conversion_uses_monday_zero() {
        let sunday = WeeklyInstant::from_sunday_zero(0, 600).unwrap();
        assert_eq!(sunday.weekday(), 6);
        let monday = WeeklyInstant::from_sunday_zero(1, 600).unwrap();
        assert_eq!(monday.weekday(), 0);
        assert_eq!(monday.minute_of_week(), 600);
        assert!(WeeklyInstant::new(7, 0).is_none());
        assert!(WeeklyInstant::new(0, 1440).is_none());
    }

    #[test]
    fn latest_rule_governs_after_wake_without_replay() {
        let mut morning_rule = on(Mode::Screen, 60, 0, 8 * 60);
        morning_rule.days = (0..=4).collect();
        let mut night_rule = off(0, 23 * 60 + 30);
        night_rule.days = (0..=6).collect();
        let rules = vec![morning_rule, night_rule];
        let morning = resolve(&rules, WeeklyInstant::new(0, 9 * 60).unwrap());
        assert_eq!(
            morning.active,
            Some(ScheduleAction::On {
                mode: Some(Mode::Screen),
                brightness: Some(60)
            })
        );
        assert_eq!(morning.next_change_minutes, Some(14 * 60 + 30));

        let late = resolve(&rules, WeeklyInstant::new(0, 23 * 60 + 45).unwrap());
        assert_eq!(late.active, Some(ScheduleAction::Off));
        assert_eq!(late.next_change_minutes, Some(8 * 60 + 15));

        // Tuesday 00:30: the Monday 23:30 off rule is still the latest event.
        let after_midnight = resolve(&rules, WeeklyInstant::new(1, 30).unwrap());
        assert_eq!(after_midnight.active, Some(ScheduleAction::Off));
    }

    #[test]
    fn previous_week_occurrence_is_considered() {
        let rules = vec![on(Mode::Static, 40, 1, 8 * 60)];
        let sunday = resolve(&rules, WeeklyInstant::new(6, 12 * 60).unwrap());
        assert!(matches!(sunday.active, Some(ScheduleAction::On { .. })));
        assert_eq!(sunday.next_change_minutes, Some(44 * 60));
    }

    #[test]
    fn exact_occurrence_is_active_and_next_change_is_next_week() {
        let rules = vec![on(Mode::Audio, 80, 2, 600)];
        let now = resolve(&rules, WeeklyInstant::new(2, 600).unwrap());
        assert!(matches!(now.active, Some(ScheduleAction::On { .. })));
        assert_eq!(now.active_rule_id.as_deref(), Some("on-2-600"));
        assert_eq!(now.next_change_minutes, Some(MINUTES_PER_WEEK));
    }

    #[test]
    fn later_rule_wins_a_same_instant_tie() {
        let mut first = on(Mode::Screen, 10, 3, 600);
        first.id = "first".into();
        let mut second = on(Mode::Static, 20, 3, 600);
        second.id = "second".into();
        let result = resolve(&[first, second], WeeklyInstant::new(3, 600).unwrap());
        assert_eq!(result.active_rule_id.as_deref(), Some("second"));
        assert_eq!(
            result.active,
            Some(ScheduleAction::On {
                mode: Some(Mode::Static),
                brightness: Some(20)
            })
        );
    }

    #[test]
    fn disabled_and_empty_rules_are_ignored() {
        let mut rule = on(Mode::Screen, 50, 0, 600);
        rule.enabled = false;
        let result = resolve(&[rule], WeeklyInstant::new(0, 700).unwrap());
        assert_eq!(result.active, None);
        assert_eq!(result.next_change_minutes, None);
    }

    #[test]
    fn applying_actions_updates_desired_state() {
        let mut power = true;
        let mut mode = Mode::Screen;
        let mut brightness = 30;
        apply_action(&ScheduleAction::Off, &mut power, &mut mode, &mut brightness);
        assert!(!power);
        assert_eq!(mode, Mode::Screen);
        apply_action(
            &ScheduleAction::On {
                mode: None,
                brightness: Some(150),
            },
            &mut power,
            &mut mode,
            &mut brightness,
        );
        assert!(power);
        assert_eq!(mode, Mode::Screen);
        assert_eq!(brightness, 100);

        let mut power = false;
        let mut mode = Mode::Off;
        let mut brightness = 10;
        apply_action(
            &ScheduleAction::On {
                mode: None,
                brightness: None,
            },
            &mut power,
            &mut mode,
            &mut brightness,
        );
        assert!(power);
        assert_eq!(mode, Mode::Static);
    }

    #[test]
    fn normalize_sorts_dedupes_and_clamps() {
        let mut rule = ScheduleRule {
            days: vec![5, 1, 5, 9],
            at_minute: 2000,
            action: ScheduleAction::On {
                mode: Some(Mode::Screen),
                brightness: Some(200),
            },
            ..ScheduleRule::default()
        };
        rule.normalize(0);
        assert_eq!(rule.id, "rule-1");
        assert_eq!(rule.days, vec![1, 5]);
        assert_eq!(rule.at_minute, 1439);
        assert_eq!(
            rule.action,
            ScheduleAction::On {
                mode: Some(Mode::Screen),
                brightness: Some(100)
            }
        );
    }
}
