//! What one chat's searches found so far, and the part of it a view has not
//! heard yet.

use {
    crate::{
        archive::{File, Found, MOST},
        text,
    },
    chrono::{DateTime, Datelike as _, Local, Utc},
    serde_json::{Value, json},
    std::{
        collections::{HashMap, HashSet},
        sync::{Arc, atomic::AtomicBool},
        time::{Duration, Instant},
    },
};

/// The most messages one chat's list holds. Later ones are only counted.
const ROWS: usize = 3_000;
/// The most searches it lists; one more starts it afresh.
pub(crate) const QUERIES: usize = 20;
/// The most of them one message to a view carries: a message holds no more
/// than 10,000 values, and a row has a dozen.
const TOLD: (usize, usize) = (400, 1_000);
/// The longest text of a row.
const TEXT: usize = 200;

#[derive(Debug)]
pub(crate) enum State {
    Running,
    Done,
    Stopped,
    Failed(String),
}

pub(crate) struct Search {
    pub text: String,
    pub state: State,
    /// The year being read.
    pub reading: Option<i32>,
    pub years_read: usize,
    /// The years it reads, the newest first.
    pub years: Vec<i32>,
    pub found: usize,
    /// Some year had more than is read of one.
    pub more: bool,
    started: Instant,
    took: Option<Duration>,
}

pub(crate) struct Board {
    /// Tells a list started afresh from the one before.
    pub serial: u64,
    pub searches: Vec<Search>,
    rows: Vec<Found>,
    known: HashSet<i64>,
    /// Which search found which message, as they came.
    hits: Vec<(usize, i64)>,
    pub pick: Option<i64>,
    /// Searches of an earlier run not made again yet, and its pick: kept as
    /// if they were, whatever is searched for meanwhile.
    pub owed: (Vec<String>, Option<i64>),
    /// The files of the messages opened, so they can be saved by their place.
    pub files: HashMap<i64, Vec<File>>,
    /// Ends what is running.
    pub stop: Arc<AtomicBool>,
}

/// How much of a board a view heard.
#[derive(Clone, Copy, Default)]
pub(crate) struct Heard {
    serial: Option<u64>,
    rows: usize,
    hits: usize,
}

impl Board {
    pub fn new(serial: u64) -> Self {
        Self {
            serial,
            searches: Vec::new(),
            rows: Vec::new(),
            known: HashSet::new(),
            hits: Vec::new(),
            pick: None,
            owed: (Vec::new(), None),
            files: HashMap::new(),
            stop: Arc::default(),
        }
    }

    /// Lists one more search, and says its place.
    pub fn begin(&mut self, text: String, years: Vec<i32>) -> usize {
        self.searches.push(Search {
            text,
            state: State::Running,
            reading: None,
            years_read: 0,
            years,
            found: 0,
            more: false,
            started: Instant::now(),
            took: None,
        });
        self.searches.len() - 1
    }

    /// What the search at `place` found in the year it read.
    pub fn add(&mut self, place: usize, mut found: Vec<Found>) {
        // Newest first, as the list shows them.
        found.sort_by(|a, b| b.sent_at.cmp(&a.sent_at));
        if let Some(search) = self.searches.get_mut(place) {
            search.years_read += 1;
            search.found += found.len();
            search.more |= found.len() >= MOST;
        }
        for mut one in found {
            if !self.known.contains(&one.id) {
                if self.rows.len() >= ROWS {
                    continue;
                }
                self.known.insert(one.id);
                let said = if one.match_snippet.trim().is_empty() {
                    &one.snippet
                } else {
                    &one.match_snippet
                };
                one.snippet = line(said, TEXT);
                one.subject = line(&one.subject, TEXT);
                one.from_name = line(&one.from_name, 80);
                one.match_snippet = String::new();
                self.hits.push((place, one.id));
                self.rows.push(one);
            } else {
                self.hits.push((place, one.id));
            }
        }
    }

    pub fn end(&mut self, place: usize, state: State) {
        if let Some(search) = self.searches.get_mut(place) {
            search.state = state;
            search.reading = None;
            search.took = Some(search.started.elapsed());
        }
    }

    pub fn has(&self, id: i64) -> bool {
        self.known.contains(&id)
    }

    /// The first `most` a search found, the newest first.
    pub fn found(&self, place: usize, most: usize) -> Vec<&Found> {
        let ids: HashSet<i64> = self
            .hits
            .iter()
            .filter(|(at, _)| *at == place)
            .map(|(_, id)| *id)
            .collect();
        let mut rows: Vec<&Found> = self
            .rows
            .iter()
            .filter(|row| ids.contains(&row.id))
            .collect();
        rows.sort_by(|a, b| b.sent_at.cmp(&a.sent_at));
        rows.truncate(most);
        rows
    }

    /// Whether a view that heard `heard` knows every message.
    pub fn is_told(&self, heard: &Heard) -> bool {
        heard.serial == Some(self.serial)
            && heard.rows >= self.rows.len()
            && heard.hits >= self.hits.len()
    }

    /// What a view that heard `heard` has to hear next to show it as it is
    /// now: a part of it, until [`Self::is_told`].
    pub fn news(&self, heard: &mut Heard) -> Value {
        let afresh = heard.serial != Some(self.serial);
        if afresh {
            *heard = Heard {
                serial: Some(self.serial),
                ..Heard::default()
            };
        }
        let rows: Vec<Value> = self.rows[heard.rows..]
            .iter()
            .take(TOLD.0)
            .map(row)
            .collect();
        let hits: Vec<Value> = self.hits[heard.hits..]
            .iter()
            .take(TOLD.1)
            .map(|(place, id)| json!([place + 1, id]))
            .collect();
        heard.rows += rows.len();
        heard.hits += hits.len();
        let searches: Vec<Value> = self
            .searches
            .iter()
            .map(|search| {
                let (state, error) = match &search.state {
                    State::Running => ("running", None),
                    State::Done => ("done", None),
                    State::Stopped => ("stopped", None),
                    State::Failed(error) => ("failed", Some(error)),
                };
                json!({
                    "text": search.text,
                    "state": state,
                    "error": error,
                    "found": search.found,
                    "more": search.more,
                    "reading": search.reading,
                    "read": search.years_read,
                    "years": search.years.len(),
                    "seconds": search.took.map(|took| (took.as_secs_f64() * 10.0).round() / 10.0),
                })
            })
            .collect();
        let years = self.searches.iter().flat_map(|search| &search.years);
        json!({
            "state": if self.searches.is_empty() { "empty" } else { "ready" },
            "afresh": afresh,
            "searches": searches,
            "first": years.clone().min(),
            "last": years.max(),
            "pick": self.pick,
            "full": self.rows.len() >= ROWS,
            "rows": rows,
            "hits": hits,
        })
    }
}

fn row(found: &Found) -> Value {
    let sent = sent(&found.sent_at);
    let local = sent.map(|sent| sent.with_timezone(&Local));
    json!({
        "id": found.id,
        "from": who(&found.from_name, &found.from_email),
        "subject": if found.subject.is_empty() { "(no subject)" } else { &found.subject },
        "text": found.snippet,
        "sent": found.sent_at,
        // The years are msgvault's own, so a bar counts what it read.
        "year": sent.map(|sent| sent.year()),
        "day": local.map(|local| local.format("%-d %b %Y").to_string()),
        "date": local.map(|local| local.format("%y-%m-%d").to_string()),
        "time": local.map(|local| local.format("%H:%M").to_string()),
        "size": text::size(found.size_estimate),
        "files": found.has_attachments,
    })
}

pub(crate) fn sent(at: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|sent| sent.with_timezone(&Utc))
}

pub(crate) fn who(name: &str, email: &str) -> String {
    let name = name.trim().trim_matches('"').trim();
    if name.is_empty() {
        email
    } else {
        name
    }
    .to_owned()
}

/// `text` on one line, cut to `most` characters.
pub(crate) fn line(text: &str, most: usize) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        // Some mail is one long word.
        if out.len() > most * 4 {
            break;
        }
    }
    out.chars()
        .filter(|char| !char.is_control())
        .take(most)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn found(id: i64, sent: &str) -> Found {
        Found {
            id,
            sent_at: format!("{sent}T10:00:00Z"),
            match_snippet: "a\r\n\r\n  b".to_owned(),
            ..Found::default()
        }
    }

    #[test]
    fn a_view_hears_each_message_once() {
        let mut board = Board::new(1);
        let mut heard = Heard::default();
        assert_eq!(board.news(&mut heard)["state"], "empty");
        let first = board.begin("a".to_owned(), vec![2026, 2025]);
        board.add(first, vec![found(1, "2026-01-01"), found(2, "2026-02-01")]);
        let news = board.news(&mut heard);
        assert_eq!(news["rows"][0]["id"], 2);
        assert_eq!(news["rows"][0]["text"], "a b");
        assert_eq!(news["afresh"], false);
        let second = board.begin("b".to_owned(), vec![2026]);
        board.add(second, vec![found(1, "2026-01-01"), found(3, "2026-03-01")]);
        board.end(second, State::Done);
        let news = board.news(&mut heard);
        assert_eq!(news["rows"].as_array().unwrap().len(), 1);
        assert_eq!(news["hits"], json!([[2, 3], [2, 1]]));
        assert_eq!(news["searches"][1]["found"], 2);
        assert_eq!(
            (&news["first"], &news["last"]),
            (&json!(2025), &json!(2026))
        );
        assert_eq!(board.found(first, 1)[0].id, 2);
        // One that comes later hears it all, and so do all once it is afresh.
        let news = board.news(&mut Heard::default());
        assert_eq!(news["rows"].as_array().unwrap().len(), 3);
        assert_eq!(Board::new(2).news(&mut heard)["afresh"], true);
    }

    #[test]
    fn a_list_does_not_grow_without_end() {
        let mut board = Board::new(1);
        let place = board.begin("a".to_owned(), vec![2026]);
        let many = i64::try_from(ROWS).unwrap() + 5;
        board.add(place, (0..many).map(|id| found(id, "2026-01-01")).collect());
        let (mut heard, mut rows) = (Heard::default(), 0);
        let mut news = json!(null);
        while !board.is_told(&heard) {
            news = board.news(&mut heard);
            assert!(moonframe_providers::from_json(&news).is_ok());
            assert_eq!(news["afresh"], rows == 0);
            rows += news["rows"].as_array().unwrap().len();
        }
        assert_eq!(rows, ROWS);
        assert_eq!(news["searches"][0]["found"], many);
        assert_eq!(news["full"], true);
    }
}
