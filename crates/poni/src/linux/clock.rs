//! Local wall-clock and monotonic time helpers for Linux.

use poni_core::datetime::{days_from_civil, LocalDateTime};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

static START: OnceLock<Instant> = OnceLock::new();

/// Convert a Unix timestamp (seconds) into local calendar time using `localtime_r`.
pub fn local_from_unix(unix_secs: i64) -> LocalDateTime {
    let t = unix_secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ptr = unsafe { libc::localtime_r(&t, &mut tm) };
    if ptr.is_null() {
        return LocalDateTime {
            year: 1970,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
        };
    }
    LocalDateTime {
        year: tm.tm_year + 1900,
        month: (tm.tm_mon + 1).clamp(1, 12) as u8,
        day: tm.tm_mday.clamp(1, 31) as u8,
        hour: tm.tm_hour.clamp(0, 23) as u8,
        minute: tm.tm_min.clamp(0, 59) as u8,
        second: tm.tm_sec.clamp(0, 59) as u8,
    }
}

/// Current local date and time.
pub fn local_now() -> LocalDateTime {
    local_from_unix(unix_now())
}

/// Current UTC Unix timestamp in whole seconds.
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Monotonic seconds since the first call in this process.
pub fn mono() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Unix timestamp for local midnight at the start of today.
pub fn local_day_start_unix() -> i64 {
    let now_u = unix_now();
    let local = local_from_unix(now_u);
    let secs_today =
        (local.hour as i64) * 3600 + (local.minute as i64) * 60 + (local.second as i64);
    now_u - secs_today
}

/// Day key string (`YYYY-MM-DD`) in local time.
pub fn today_key() -> String {
    local_now().day_key()
}

/// True when `date` falls within valid Gregorian bounds.
#[allow(dead_code)]
pub fn days_since_epoch(dt: &LocalDateTime) -> i64 {
    days_from_civil(dt.year, dt.month, dt.day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_now_returns_sane_calendar_values() {
        let now = local_now();
        assert!(now.year >= 2024 && now.year <= 2100);
        assert!((1..=12).contains(&now.month));
        assert!((1..=31).contains(&now.day));
        assert!(now.hour < 24);
        assert!(now.minute < 60);
        assert!(now.second < 60);
    }

    #[test]
    fn local_from_unix_handles_leap_day_without_drift() {
        // 2024-02-29 12:00:00 UTC is 1709208000; regardless of timezone offset
        // it must stay within 2024-02-28 .. 2024-03-01 and never produce month 13.
        let dt = local_from_unix(1_709_208_000);
        assert_eq!(dt.year, 2024);
        assert!(dt.month == 2 || dt.month == 3);
        assert!((1..=31).contains(&dt.day));
    }

    #[test]
    fn mono_is_non_decreasing() {
        let a = mono();
        let b = mono();
        assert!(b >= a);
    }

    #[test]
    fn local_day_start_is_within_last_24h() {
        let now = unix_now();
        let start = local_day_start_unix();
        assert!(start <= now);
        assert!(now - start < 86_400);
    }
}
