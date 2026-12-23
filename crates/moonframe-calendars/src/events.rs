//! Events as a source gives them, and the days a reader asks for.

use {
    chrono::{Datelike as _, Days, Local, Months, NaiveDate, NaiveDateTime, Weekday},
    serde::Deserialize,
};

/// Furthest a view may be paged, in days, weeks or months.
const FURTHEST: u32 = 1200;
/// Most days one question spans.
const MOST_DAYS: u32 = 92;

/// One time an event takes place: a repeating one is there for each.
/// Times are the user's own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Event {
    pub id: String,
    pub calendar: String,
    /// The calendar's colour, `#rrggbb`.
    pub color: Option<String>,
    pub title: String,
    pub start: NaiveDateTime,
    /// Not part of it: midnight for an all-day one.
    pub end: NaiveDateTime,
    pub all_day: bool,
    pub place: Option<String>,
    pub people: Vec<String>,
    pub url: Option<String>,
    pub tentative: bool,
}

impl Event {
    /// Whether every word of `words` (in lower case) is in what it says.
    pub fn says(&self, words: &str) -> bool {
        let text = format!(
            "{} {} {} {}",
            self.title,
            self.place.as_deref().unwrap_or_default(),
            self.people.join(" "),
            self.calendar
        )
        .to_lowercase();
        words.split_whitespace().all(|word| text.contains(word))
    }
}

/// Where events come from. Used on one thread, which may wait on it.
pub(crate) trait Source {
    /// Asks the system for access if it never was; an error says why there
    /// is none, in words for the user.
    fn access(&self) -> Result<(), String>;
    /// The events of the days from `from` up to `to`, not included.
    fn events(&self, from: NaiveDate, to: NaiveDate) -> Result<Vec<Event>, String>;
    fn week_starts(&self) -> Weekday;
    /// Why the system gives none, if it was asked and said no; asks nothing.
    fn denied(&self) -> Option<String> {
        None
    }
}

/// What a mod asks to see: `{ view = "week", at = 1 }` is next week.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ask {
    #[serde(default)]
    pub view: View,
    /// How many days, weeks or months from now.
    #[serde(default)]
    pub at: i32,
    /// Counts from this day instead of today.
    #[serde(default)]
    pub day: Option<NaiveDate>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum View {
    // keep-sorted start
    Day,
    Month,
    #[default]
    Week,
    // keep-sorted end
}

/// The days a view shows, `to` not included.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Span {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The month shown, whose first and last weeks reach into others.
    pub month: Option<(i32, u32)>,
}

pub(crate) fn today() -> NaiveDate {
    Local::now().date_naive()
}

fn week_of(day: NaiveDate, starts: Weekday) -> NaiveDate {
    day.week(starts).first_day()
}

impl Ask {
    pub fn span(&self, today: NaiveDate, starts: Weekday) -> Result<Span, String> {
        if self.at.unsigned_abs() > FURTHEST {
            return Err(format!("`at` goes up to {FURTHEST} either way"));
        }
        self.reach(self.day.unwrap_or(today), starts)
            .ok_or_else(|| "that date is out of reach".to_owned())
    }

    fn reach(&self, base: NaiveDate, starts: Weekday) -> Option<Span> {
        // The far ends of what a date can hold, where a week would not fit.
        if !(1900..=2200).contains(&base.year()) {
            return None;
        }
        let days =
            |from: NaiveDate, count: i64| from.checked_add_signed(chrono::Duration::days(count));
        let at = i64::from(self.at);
        Some(match self.view {
            View::Day => {
                let from = days(base, at)?;
                Span {
                    from,
                    to: days(from, 1)?,
                    month: None,
                }
            },
            View::Week => {
                let from = days(week_of(base, starts), at * 7)?;
                Span {
                    from,
                    to: days(from, 7)?,
                    month: None,
                }
            },
            View::Month => {
                let months = Months::new(self.at.unsigned_abs());
                let first = base.with_day(1)?;
                let first = if self.at < 0 {
                    first.checked_sub_months(months)?
                } else {
                    first.checked_add_months(months)?
                };
                let last = first
                    .checked_add_months(Months::new(1))?
                    .checked_sub_days(Days::new(1))?;
                Span {
                    from: week_of(first, starts),
                    to: days(week_of(last, starts), 7)?,
                    month: Some((first.year(), first.month())),
                }
            },
        })
    }
}

/// What an agent asks: some days, and words an event must have.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Search {
    #[serde(default)]
    pub from: Option<NaiveDate>,
    #[serde(default)]
    pub days: Option<u32>,
    #[serde(default)]
    pub words: Option<String>,
}

impl Search {
    pub fn span(&self, today: NaiveDate) -> Result<Span, String> {
        let days = self.days.unwrap_or(7);
        if !(1..=MOST_DAYS).contains(&days) {
            return Err(format!("`days` is 1 to {MOST_DAYS}"));
        }
        let from = self.from.unwrap_or(today);
        let to = (1900..=2200)
            .contains(&from.year())
            .then(|| from.checked_add_days(Days::new(u64::from(days))))
            .flatten()
            .ok_or("that date is out of reach")?;
        Ok(Span {
            from,
            to,
            month: None,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn span(view: View, at: i32, starts: Weekday) -> (NaiveDate, NaiveDate) {
        let ask = Ask {
            view,
            at,
            day: None,
        };
        let span = ask.span(day("2026-12-23"), starts).unwrap();
        (span.from, span.to)
    }

    #[test]
    fn a_view_covers_whole_weeks_from_the_users_first_day() {
        let (mon, sun) = (Weekday::Mon, Weekday::Sun);
        assert_eq!(
            span(View::Week, 0, mon),
            (day("2026-12-21"), day("2026-12-28"))
        );
        assert_eq!(
            span(View::Week, 0, sun),
            (day("2026-12-20"), day("2026-12-27"))
        );
        assert_eq!(
            span(View::Week, -1, mon),
            (day("2026-12-14"), day("2026-12-21"))
        );
        assert_eq!(
            span(View::Day, 1, mon),
            (day("2026-12-24"), day("2026-12-25"))
        );
        // December 2026 starts on a Tuesday and ends on a Thursday.
        assert_eq!(
            span(View::Month, 0, mon),
            (day("2026-11-30"), day("2027-01-04"))
        );
        // From the 31st too, February has its own first and last day.
        let ask = Ask {
            view: View::Month,
            at: 2,
            day: Some(day("2026-12-31")),
        };
        assert_eq!(ask.span(today(), mon).unwrap().month, Some((2027, 2)));
    }

    #[test]
    fn what_is_out_of_reach_is_refused() {
        for ask in [
            Ask {
                at: i32::MIN,
                ..Ask::default()
            },
            Ask {
                at: 1201,
                ..Ask::default()
            },
            Ask {
                day: Some(NaiveDate::MAX),
                ..Ask::default()
            },
            Ask {
                day: Some(NaiveDate::MIN),
                view: View::Month,
                at: 0,
            },
        ] {
            assert!(ask.span(today(), Weekday::Mon).is_err(), "{ask:?}");
        }
        for days in [0, 93] {
            let search = Search {
                days: Some(days),
                ..Search::default()
            };
            assert!(search.span(today()).is_err());
        }
        let search = Search {
            from: Some(NaiveDate::MAX),
            ..Search::default()
        };
        assert!(search.span(today()).is_err());
    }
}
