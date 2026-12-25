//! The days a list is of: `days = 7` for the last seven, today among them, or
//! `from` and `to`, two dates, both in it and either left out. They are days
//! of the user's own time zone.

use {
    super::db::Result,
    chrono::{DateTime, Days, NaiveDate, TimeDelta, TimeZone},
    serde_json::Value,
};

/// The most days `days` asks for.
const MOST: f64 = 3660.0;

/// The days `first` to `last`, no `first` being since ever.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Span {
    first: Option<NaiveDate>,
    last: NaiveDate,
}

impl Span {
    /// What `message` asks for at `now`; `None` when it names no days.
    pub(super) fn read<Z: TimeZone>(message: &Value, now: u64, zone: &Z) -> Result<Option<Self>> {
        let date = |key: &str| match message.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(date) => (date.as_str())
                .and_then(|date| date.parse::<NaiveDate>().ok())
                .map(Some)
                .ok_or_else(|| format!("`{key}` is a date, such as \"2026-03-14\"")),
        };
        let today = at(now, zone).ok_or("the clock can't be read")?.date_naive();
        if let Some(days) = message.get("days").filter(|days| !days.is_null()) {
            let days = days.as_f64().filter(|days| (1.0..=MOST).contains(days));
            let days = days.ok_or("`days` is how many, from 1")? as u64;
            return Ok(Some(Self {
                first: today.checked_sub_days(Days::new(days - 1)),
                last: today,
            }));
        }
        let (first, last) = (date("from")?, date("to")?);
        if first.is_none() && last.is_none() {
            return Ok(None);
        }
        let last = last.unwrap_or(today);
        if first.is_some_and(|first| first > last) {
            return Err("`from` is after `to`".into());
        }
        Ok(Some(Self { first, last }))
    }

    /// From when, and until before when, as the database has it.
    pub(super) fn limits<Z: TimeZone>(self, zone: &Z) -> (i64, i64) {
        let from = self.first.map_or(i64::MIN, |first| midnight(first, zone));
        let after = self.last.succ_opt();
        (from, after.map_or(i64::MAX, |after| midnight(after, zone)))
    }
}

/// When `day` begins. Some zones skip its first hour once a year.
fn midnight<Z: TimeZone>(day: NaiveDate, zone: &Z) -> i64 {
    let start = day.and_time(chrono::NaiveTime::MIN);
    (0..=3)
        .find_map(|hours| {
            let local = start.checked_add_signed(TimeDelta::hours(hours))?;
            zone.from_local_datetime(&local).earliest()
        })
        .map_or_else(
            || start.and_utc().timestamp_millis(),
            |at| at.timestamp_millis(),
        )
}

fn at<Z: TimeZone>(at: u64, zone: &Z) -> Option<DateTime<Z>> {
    zone.timestamp_millis_opt(i64::try_from(at).ok()?).single()
}

/// `at` as a date and time that sort as text: "2026-03-14T09:41:05".
pub(super) fn stamp<Z: TimeZone>(when: u64, zone: &Z) -> String
where
    Z::Offset: std::fmt::Display,
{
    at(when, zone).map_or_else(String::new, |at| at.format("%Y-%m-%dT%H:%M:%S").to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{
            super::db::{sql, time},
            *,
        },
        chrono::FixedOffset,
        serde_json::json,
    };

    fn zone() -> FixedOffset {
        FixedOffset::east_opt(2 * 3600).unwrap()
    }

    /// Unix milliseconds of an hour in that zone.
    fn hour(text: &str) -> u64 {
        time(
            DateTime::parse_from_rfc3339(&format!("{text}:00+02:00"))
                .unwrap()
                .timestamp_millis(),
        )
    }

    #[test]
    fn a_week_is_today_and_the_six_days_before() {
        let now = hour("2026-12-24T00:30");
        let span = Span::read(&json!({ "days": 7 }), now, &zone())
            .unwrap()
            .unwrap();
        let (from, before) = span.limits(&zone());
        assert_eq!(from, sql(hour("2026-12-18T00:00")));
        assert_eq!(before, sql(hour("2026-12-25T00:00")));
        assert_eq!(stamp(now, &zone()), "2026-12-24T00:30:00");
    }

    #[test]
    fn dates_are_both_in_it_and_either_may_be_left_out() {
        let now = hour("2026-12-24T12:00");
        let read = |message: Value| Span::read(&message, now, &zone());
        let span = read(json!({ "from": "2026-12-01", "to": "2026-12-02" }))
            .unwrap()
            .unwrap();
        assert_eq!(
            span.limits(&zone()),
            (sql(hour("2026-12-01T00:00")), sql(hour("2026-12-03T00:00")))
        );
        let since = read(json!({ "from": "2026-12-20" })).unwrap().unwrap();
        assert_eq!(since.limits(&zone()).1, sql(hour("2026-12-25T00:00")));
        let until = read(json!({ "to": "2026-12-20" })).unwrap().unwrap();
        assert_eq!(until.limits(&zone()).0, i64::MIN);
        assert_eq!(read(json!({})).unwrap(), None);
        for wrong in [
            json!({ "days": 0 }),
            json!({ "days": "week" }),
            json!({ "from": "monday" }),
            json!({ "from": "2026-12-03", "to": "2026-12-01" }),
        ] {
            assert!(read(wrong.clone()).is_err(), "{wrong}");
        }
    }
}
