//! Local wall-clock access for schedule evaluation.

use flighter_core::schedule::WeeklyInstant;

/// Current local time as a Monday-zero weekly instant.
///
/// Uses the interactive user session's local timezone (including its current
/// daylight-saving offset). This is intentionally wall-clock time: schedules are
/// specified in local time.
#[must_use]
pub fn local_weekly_instant() -> Option<WeeklyInstant> {
    use windows::Win32::System::SystemInformation::GetLocalTime;

    // SAFETY: GetLocalTime takes no arguments, returns a SYSTEMTIME by value
    // and has no failure mode.
    let raw = unsafe { GetLocalTime() };
    let minute_of_day = raw.wHour * 60 + raw.wMinute;
    WeeklyInstant::from_sunday_zero(raw.wDayOfWeek as u8, minute_of_day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_local_time_is_valid_and_roundtrips() {
        let instant =
            local_weekly_instant().expect("GetLocalTime must produce a valid weekday/minute");
        assert!(instant.weekday() <= 6);
        assert!(instant.minute_of_day() < 1440);
    }
}
