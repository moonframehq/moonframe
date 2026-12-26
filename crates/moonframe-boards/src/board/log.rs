//! The changes made, for undo and for one sent twice.

use {
    super::{Made, item::Slot},
    serde::{Deserialize, Serialize},
    serde_json::Value,
    std::collections::VecDeque,
};

/// Changes kept.
const MOST: usize = 1_000;
/// Values all of those may hold.
const MOST_PARTS: usize = 40_000;
/// Bytes those may take, about.
const MOST_BYTES: usize = 8 * 1024 * 1024;

/// A value and the revision it is from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Was {
    pub(crate) value: Value,
    pub(crate) mark: u64,
}

impl From<&Slot> for Was {
    fn from(slot: &Slot) -> Self {
        Self {
            value: slot.value.clone(),
            mark: slot.mark,
        }
    }
}

/// One value a change replaced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Part {
    pub(crate) item: String,
    pub(crate) slot: String,
    pub(crate) was: Was,
    pub(crate) now: Was,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum State {
    // keep-sorted start
    /// It can be undone.
    Done,
    /// Neither: an undo itself, or one undone before its writer went on.
    Over,
    /// It can be done again.
    Undone,
    // keep-sorted end
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// Its place among the board's.
    pub(crate) n: u64,
    pub(crate) id: String,
    pub(crate) by: String,
    /// The revision it made, or the one it left as it was.
    pub(crate) revision: u64,
    pub(crate) state: State,
    pub(crate) parts: Vec<Part>,
}

impl Entry {
    /// The bytes it takes, about.
    fn size(&self) -> usize {
        let text = |was: &Was| was.value.as_str().map_or(0, str::len);
        let part = |part: &Part| {
            size_of::<Part>()
                + part.item.len()
                + part.slot.len()
                + text(&part.was)
                + text(&part.now)
        };
        size_of::<Self>() + self.parts.iter().map(part).sum::<usize>()
    }

    pub(crate) fn made(&self) -> Made {
        Made {
            revision: self.revision,
            new: !self.parts.is_empty(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Log {
    entries: VecDeque<Entry>,
    parts: usize,
    bytes: usize,
}

impl Log {
    /// The bytes it takes, about.
    pub(crate) fn size(&self) -> usize {
        self.bytes
    }

    pub(crate) fn find(&self, by: &str, id: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.id == id && entry.by == by)
    }

    pub(crate) fn next(&self) -> u64 {
        self.entries.back().map_or(1, |entry| entry.n + 1)
    }

    /// Those of `by` that can be undone, the last first; with `again`, those
    /// undone, the last undone first: the oldest, as they went newest first.
    pub(crate) fn turnable(&self, by: &str, again: bool) -> impl Iterator<Item = &Entry> {
        let state = if again {
            State::Undone
        } else {
            State::Done
        };
        let count = self.entries.len();
        (0..count)
            .filter_map(move |at| {
                self.entries.get(if again {
                    at
                } else {
                    count - 1 - at
                })
            })
            .filter(move |entry| entry.by == by && entry.state == state)
    }

    /// Those of `by` that can be done again, which a new change ends.
    pub(crate) fn undone(&self, by: &str) -> Vec<u64> {
        self.entries
            .iter()
            .filter(|entry| entry.by == by && entry.state == State::Undone)
            .map(|entry| entry.n)
            .collect()
    }

    pub(crate) fn mark(&mut self, n: u64, state: State) {
        if let Ok(at) = self.entries.binary_search_by_key(&n, |entry| entry.n)
            && let Some(entry) = self.entries.get_mut(at)
        {
            entry.state = state;
        }
    }

    pub(crate) fn push(&mut self, entry: Entry) {
        self.parts += entry.parts.len();
        self.bytes += entry.size();
        self.entries.push_back(entry);
    }

    /// Drops the oldest there is no room for: the first `n` still kept, if
    /// any went.
    pub(crate) fn trim(&mut self) -> Option<u64> {
        let mut went = false;
        while self.entries.len() > MOST
            || (self.entries.len() > 1 && (self.parts > MOST_PARTS || self.bytes > MOST_BYTES))
        {
            if let Some(entry) = self.entries.pop_front() {
                self.parts -= entry.parts.len();
                self.bytes -= entry.size();
                went = true;
            }
        }
        went.then(|| self.entries.front().map_or(u64::MAX, |entry| entry.n))
    }
}
