//! When a chat last changed, as a list says it: the heading it goes under
//! and the time beside it, in the user's own time zone.

use chrono::{DateTime, Datelike as _, Days, TimeZone};

/// The heading ("Today", "November", "2025") and the time ("14:20", "Nov 28",
/// "Jan 2025") of `at`, read at `now`, both in Unix milliseconds.
pub(super) fn label<Z: TimeZone>(at: u64, now: u64, zone: &Z) -> (String, String)
where
    Z::Offset: std::fmt::Display,
{
    let (Some(at), Some(now)) = (local(at, zone), local(now, zone)) else {
        return (String::new(), String::new());
    };
    let (day, today) = (at.date_naive(), now.date_naive());
    let clock = || at.format("%H:%M").to_string();
    if day == today {
        ("Today".to_owned(), clock())
    } else if Some(day) == today.checked_sub_days(Days::new(1)) {
        ("Yesterday".to_owned(), clock())
    } else if day.year() == today.year() {
        (at.format("%B").to_string(), at.format("%b %-d").to_string())
    } else {
        (at.format("%Y").to_string(), at.format("%b %Y").to_string())
    }
}

/// The number of the day `now` is in: another one also when the clock was set
/// back.
pub(super) fn of<Z: TimeZone>(now: u64, zone: &Z) -> i32 {
    local(now, zone).map_or(0, |now| now.num_days_from_ce())
}

fn local<Z: TimeZone>(at: u64, zone: &Z) -> Option<DateTime<Z>> {
    zone.timestamp_millis_opt(i64::try_from(at).ok()?).single()
}
