//! Made-up events around today, for trying a window or taking its picture
//! without anyone's calendar: `sample = true` in provider.toml's `[settings]`.

use {
    crate::events::{Event, Source, today},
    chrono::{Days, NaiveDate, NaiveTime, Weekday},
};

pub(crate) struct Sample;

/// Day of the week from Monday, start and end in minutes, title, calendar,
/// colour, place.
type Row = (
    u64,
    u32,
    u32,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

const WEEK: &[Row] = &[
    (
        0,
        540,
        600,
        "Sample: weekly planning",
        "Work",
        "#3b82f6",
        "Room 2",
    ),
    (0, 1110, 1170, "Sample: swimming", "Home", "#22c55e", "Pool"),
    (1, 600, 690, "Sample: design review", "Work", "#3b82f6", ""),
    (1, 630, 660, "Sample: call with Sam", "Work", "#3b82f6", ""),
    (
        2,
        750,
        810,
        "Sample: lunch with Alex",
        "Home",
        "#22c55e",
        "Corner café",
    ),
    (
        3,
        0,
        1440,
        "Sample: Alex's birthday",
        "Birthdays",
        "#a855f7",
        "",
    ),
    (3, 840, 930, "Sample: demo", "Work", "#3b82f6", ""),
    (4, 570, 600, "Sample: stand-up", "Work", "#3b82f6", ""),
    (5, 660, 780, "Sample: market", "Home", "#22c55e", ""),
];

impl Source for Sample {
    fn access(&self) -> Result<(), String> {
        Ok(())
    }

    fn events(&self, from: NaiveDate, to: NaiveDate) -> Result<Vec<Event>, String> {
        let monday = today().week(Weekday::Mon).first_day();
        let events = WEEK
            .iter()
            .filter_map(|&(day, start, end, title, calendar, color, place)| {
                let midnight = monday
                    .checked_add_days(Days::new(day))?
                    .and_time(NaiveTime::MIN);
                Some(Event {
                    id: title.to_owned(),
                    calendar: calendar.to_owned(),
                    color: Some(color.to_owned()),
                    title: title.to_owned(),
                    start: midnight + chrono::Duration::minutes(start.into()),
                    end: midnight + chrono::Duration::minutes(end.into()),
                    all_day: end - start == 1440,
                    place: (!place.is_empty()).then(|| place.to_owned()),
                    people: Vec::new(),
                    url: None,
                    tentative: false,
                })
            })
            .filter(|event| event.start.date() < to && event.end.date() >= from);
        Ok(events.collect())
    }

    fn week_starts(&self) -> Weekday {
        Weekday::Mon
    }
}
