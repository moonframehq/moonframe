//! Puts what was said back in the chats' data, as it showed at a time.

use {
    super::{By, CUT, Cut, ELLIPSIS, Mark, Part, SAID, each_chat, first, last, lines, messages},
    serde_json::Value,
    std::{collections::HashMap, time::Duration},
};

/// Shown for a message that is nowhere now.
pub(super) const GONE: &str = "This message is no longer in your chats.";

/// Finds what was said again.
pub trait Texts {
    /// The message of `chat` that `mark` is of. `None` when it is gone.
    fn find(&self, chat: &str, by: By, mark: &Mark) -> Option<&str>;
}

/// A message by its chat, then its row.
type Rows<T> = HashMap<String, HashMap<String, T>>;

fn of<'a, T>(rows: &'a Rows<T>, chat: &str, key: &str) -> Option<&'a T> {
    rows.get(chat)?.get(key)
}

/// How much of each message showed when, learnt from the whole log first, so
/// that an answer can come in smoothly between two times it was looked at.
pub struct Said {
    rows: Rows<Shown>,
    /// How often a message coming in was looked at: what is new at one time
    /// came in since the time before, not in a pause before that.
    every: u64,
}

struct Shown {
    by: By,
    /// What finds it best.
    mark: Mark,
    /// Its text, once found.
    text: Option<String>,
    /// How many of its first characters, at which time.
    at: Vec<(u64, usize)>,
}

/// What came of putting the messages back.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Back {
    /// Messages whose text was nowhere.
    pub missing: usize,
}

fn mark(row: &serde_json::Map<String, Value>) -> Option<Mark> {
    let text = row.get("text").filter(|text| text.get(SAID).is_some())?;
    Mark::deserialize_from(text)
}

impl Mark {
    fn deserialize_from(value: &Value) -> Option<Self> {
        serde::Deserialize::deserialize(value).ok()
    }
}

impl Said {
    pub fn new(every: Duration) -> Self {
        Self {
            rows: HashMap::new(),
            every: every.as_millis() as u64,
        }
    }

    /// Notes the messages of the chats' data at a time. Call it in order.
    pub fn note(&mut self, at_ms: u64, chats: &mut Value) {
        messages(chats, |message| {
            let Some(mark) = mark(message.row) else {
                return;
            };
            let chat = self.rows.entry(message.chat.to_owned()).or_default();
            let row = chat.entry(message.key.to_owned()).or_insert_with(|| Shown {
                by: message.by,
                mark,
                text: None,
                at: Vec::new(),
            });
            if mark.worth() > row.mark.worth() {
                row.mark = mark;
            }
            // How much of the end shows says nothing of how much came in.
            if matches!(mark.part, Part::Whole | Part::Coming)
                && row.at.last().is_none_or(|(_, last)| *last != mark.shown)
            {
                row.at.push((at_ms, mark.shown));
            }
        });
    }

    /// The chats with messages.
    pub fn chats(&self) -> impl Iterator<Item = &str> {
        self.rows.keys().map(String::as_str)
    }

    /// Finds the text of every message, once all are noted.
    pub fn resolve(&mut self, texts: &impl Texts) {
        for (chat, rows) in &mut self.rows {
            for row in rows.values_mut() {
                row.text = texts.find(chat, row.by, &row.mark).map(str::to_owned);
            }
        }
    }

    /// Puts the texts back as they showed at a time.
    pub fn put_back(&self, at_ms: u64, chats: &mut Value, cut: Cut) -> Back {
        let mut missing = 0;
        messages(chats, |message| {
            let Some(mark) = mark(message.row) else {
                return;
            };
            let text = of(&self.rows, message.chat, message.key)
                .and_then(|row| row.showed(&mark, at_ms, self.every))
                .unwrap_or_else(|| {
                    missing += 1;
                    GONE.to_owned()
                });
            message.row.insert("text".to_owned(), text.into());
        });
        for chat in each_chat(chats) {
            for (field, line) in lines(chat, cut) {
                let held = chat.pointer_mut(&format!("/view/{field}"));
                if let Some(held) = held.filter(|held| held.get(CUT).is_some()) {
                    *held = line.into();
                }
            }
        }
        Back { missing }
    }

    /// The times in which more of a message came in, in order, none within
    /// another.
    pub fn coming(&self) -> Vec<(u64, u64)> {
        let rows = self.rows.values().flat_map(HashMap::values);
        let mut times: Vec<_> = rows
            .flat_map(|row| row.at.windows(2))
            .filter_map(|pair| match pair {
                [(from, some), (to, more)] if more > some => {
                    Some(((*from).max(to.saturating_sub(self.every)), *to))
                },
                _ => None,
            })
            .collect();
        times.sort_unstable();
        times.dedup_by(|next, last| {
            let joined = next.0 <= last.1;
            if joined {
                last.1 = last.1.max(next.1);
            }
            joined
        });
        times
    }
}

impl Shown {
    /// The text as `mark` says it showed; `None` when it is gone.
    fn showed(&self, mark: &Mark, at_ms: u64, every: u64) -> Option<String> {
        if mark.shown == 0 {
            return Some(String::new());
        }
        let text = self.text.as_deref()?;
        match mark.part {
            Part::Whole | Part::Coming => {
                let shown = self.count(at_ms, every).unwrap_or(mark.shown);
                Some(first(text, shown).unwrap_or(text).to_owned())
            },
            Part::Head => Some(format!("{}{ELLIPSIS}", first(text, mark.shown)?)),
            Part::Tail => Some(format!("{ELLIPSIS}{}", last(text, mark.shown)?)),
        }
    }

    /// How many characters showed at a time.
    fn count(&self, at_ms: u64, every: u64) -> Option<usize> {
        let next = self.at.partition_point(|(at, _)| *at <= at_ms);
        let (seen, some) = *self.at.get(next.checked_sub(1)?)?;
        let Some((to, more)) = self.at.get(next).copied().filter(|(_, more)| *more > some) else {
            return Some(some);
        };
        let from = seen.max(to.saturating_sub(every));
        let part = at_ms.saturating_sub(from) as f64 / (to - from).max(1) as f64;
        Some(some + ((more - some) as f64 * part) as usize)
    }
}
