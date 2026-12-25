//! A search cut into years. msgvault reads a date operator given twice as
//! the last one alone, and one beside a `|` as that side's only, so the
//! dates the query has are taken out and each side gets its own, narrowed.

use chrono::{Datelike as _, Days, Months, NaiveDate};

/// A query as its alternatives, each with the days it asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Query(Vec<Side>);

#[derive(Debug, Default, PartialEq, Eq)]
struct Side {
    words: String,
    /// The first day.
    after: Option<NaiveDate>,
    /// The day after the last.
    before: Option<NaiveDate>,
}

impl Query {
    pub fn read(text: &str, today: NaiveDate) -> Self {
        let mut sides = vec![Side::default()];
        for word in words(text) {
            if word == "|" {
                sides.push(Side::default());
            } else if let Some(side) = sides.last_mut() {
                side.take(word, today);
            }
        }
        // One left empty by a stray `|` would match everything.
        if sides.iter().any(|side| !side.is_empty()) {
            sides.retain(|side| !side.is_empty());
        }
        Self(sides)
    }

    /// What to ask for the messages of `year` alone; nothing when the query
    /// wants none of it.
    pub fn in_year(&self, year: i32) -> Option<String> {
        let first = NaiveDate::from_ymd_opt(year, 1, 1)?;
        let next = NaiveDate::from_ymd_opt(year + 1, 1, 1)?;
        let sides: Vec<String> = self
            .0
            .iter()
            .filter_map(|side| {
                let after = side.after.map_or(first, |after| after.max(first));
                let before = side.before.map_or(next, |before| before.min(next));
                (after < before).then(|| {
                    format!("{} after:{after} before:{before}", side.words)
                        .trim_start()
                        .to_owned()
                })
            })
            .collect();
        (!sides.is_empty()).then(|| sides.join(" | "))
    }
}

impl Side {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn take(&mut self, word: &str, today: NaiveDate) {
        let dated = word.split_once(':').and_then(|(name, value)| {
            let value = value.trim_matches('"');
            Some(match name.to_ascii_lowercase().as_str() {
                "after" => (true, value.parse().ok()?),
                "before" => (false, value.parse().ok()?),
                "newer_than" => (true, ago(value, today)?),
                "older_than" => (false, ago(value, today)?),
                _ => return None,
            })
        });
        match dated {
            Some((true, day)) => self.after = Some(self.after.map_or(day, |had| had.max(day))),
            Some((false, day)) => self.before = Some(self.before.map_or(day, |had| had.min(day))),
            // Else msgvault says what it makes of it.
            None => {
                if !self.words.is_empty() {
                    self.words.push(' ');
                }
                self.words.push_str(word);
            },
        }
    }
}

/// `7d`, `2w`, `1m` or `1y` before today.
fn ago(value: &str, today: NaiveDate) -> Option<NaiveDate> {
    let (count, unit) = value.split_at_checked(value.len().checked_sub(1)?)?;
    let count: u32 = count.parse().ok()?;
    match unit {
        "d" => today.checked_sub_days(Days::new(count.into())),
        "w" => today.checked_sub_days(Days::new(u64::from(count) * 7)),
        "m" => today.checked_sub_months(Months::new(count)),
        "y" => today.checked_sub_months(Months::new(count.checked_mul(12)?)),
        _ => None,
    }
}

/// The words of `text`, those in quotes as one.
fn words(text: &str) -> Vec<&str> {
    let (mut words, mut start, mut quoted) = (Vec::new(), None, false);
    for (at, char) in text.char_indices() {
        if char == '"' {
            quoted = !quoted;
        }
        if char.is_whitespace() && !quoted {
            if let Some(start) = start.take() {
                words.push(&text[start..at]);
            }
        } else {
            start.get_or_insert(at);
        }
    }
    words.extend(start.map(|start| &text[start..]));
    words
}

/// The years to read, the newest first: from the archive's first, or as far
/// back as mail goes when it can't tell.
pub(crate) fn years(first: Option<i32>, today: NaiveDate) -> Vec<i32> {
    let last = today.year();
    let first = first.unwrap_or(1990).clamp(1970, last);
    (first..=last).rev().collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn read(text: &str) -> Query {
        Query::read(text, NaiveDate::from_ymd_opt(2026, 12, 24).unwrap())
    }

    #[test]
    fn each_side_gets_the_year() {
        assert_eq!(
            read(r#"lave-linge | "washing | machine" from:bob"#)
                .in_year(2021)
                .unwrap(),
            r#"lave-linge after:2021-01-01 before:2022-01-01 | "washing | machine" from:bob after:2021-01-01 before:2022-01-01"#
        );
    }

    #[test]
    fn the_querys_own_dates_narrow_it() {
        let query = read("invoice after:2020-06-01 after:2020-01-01 before:2022-03-01");
        assert_eq!(
            query.in_year(2020).unwrap(),
            "invoice after:2020-06-01 before:2021-01-01"
        );
        assert_eq!(
            query.in_year(2022).unwrap(),
            "invoice after:2022-01-01 before:2022-03-01"
        );
        assert_eq!(query.in_year(2019), None);
        assert_eq!(query.in_year(2023), None);
        // A side with no dates still reads the year.
        let query = read("a before:2010-01-01 | b");
        assert_eq!(
            query.in_year(2020).unwrap(),
            "b after:2020-01-01 before:2021-01-01"
        );
    }

    #[test]
    fn days_ago_are_dates() {
        assert_eq!(
            read("x newer_than:2w").in_year(2026).unwrap(),
            "x after:2026-12-10 before:2027-01-01"
        );
        assert_eq!(read("x older_than:1y").in_year(2026), None);
        // What is no date is msgvault's to refuse.
        assert_eq!(
            read("x after:soon").in_year(2026).unwrap(),
            "x after:soon after:2026-01-01 before:2027-01-01"
        );
    }

    #[test]
    fn a_stray_bar_does_not_ask_for_everything() {
        assert_eq!(read("| x |").0.len(), 1);
        assert_eq!(
            read("after:2026-01-01").in_year(2026).unwrap(),
            "after:2026-01-01 before:2027-01-01"
        );
    }
}
