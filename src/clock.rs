//! The server's clock. Every memory is dated by it, in the server's time zone, so the days in
//! one log never run backwards however many machines write to it.

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use crate::core::Date;

/// Fails when `TZ` names a time zone this machine does not know, which every date would
/// otherwise take for UTC.
pub fn check() -> Result<(), String> {
    match std::env::var("TZ") {
        Ok(name) if !name.is_empty() => TimeZone::try_system()
            .map(|_| ())
            .map_err(|error| format!("the time zone TZ={name}: {error}")),
        _ => Ok(()),
    }
}

/// Now, in unix milliseconds.
pub fn now() -> i64 {
    Timestamp::now().as_millisecond()
}

/// The day it was at `at`, a time in unix milliseconds.
pub fn day(at: i64) -> Date {
    let day = local(at).date();
    Date::new(day.year() as u16, day.month() as u8, day.day() as u8).expect("a calendar day")
}

/// `at` as `2026-12-01 14:05`.
pub fn minute(at: i64) -> String {
    local(at).strftime("%Y-%m-%d %H:%M").to_string()
}

/// How long ago `at` was, in one unit: `now`, `5 min ago`, `3 h ago`, `2 days ago`.
pub fn ago(at: i64, now: i64) -> String {
    let minutes = (now - at).max(0) / 60_000;
    match minutes {
        0 => "now".to_owned(),
        1..60 => format!("{minutes} min ago"),
        60..2880 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

fn local(at: i64) -> DateTime {
    // the years a Date holds, well inside what jiff can count
    let at = at.clamp(0, 253_000_000_000_000);
    let at = Timestamp::from_millisecond(at).expect("a time within range");
    TimeZone::system().to_datetime(at)
}
