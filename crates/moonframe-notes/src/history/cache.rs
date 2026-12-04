//! Answers that walk a note's history, kept until `HEAD` moves. Views run
//! again on every index change and every mod's ask; without this, each run
//! would re-read and re-parse up to `LOCK_HISTORY_DEPTH` versions of a note.

use {
    super::{HistoryEntry, Locks},
    std::{collections::HashMap, sync::Mutex},
};

/// Notes (or logs) kept per `HEAD`, so a mod asking about many notes cannot
/// grow the cache without bound.
const MAX_ENTRIES: usize = 256;

type LogKey = (String, usize, Option<String>);

#[derive(Default)]
struct Kept {
    head: Option<String>,
    locks: HashMap<String, Locks>,
    logs: HashMap<LogKey, Vec<HistoryEntry>>,
}

#[derive(Default)]
pub(super) struct WalkCache(Mutex<Kept>);

impl WalkCache {
    /// The cache for `head`, emptied first when `HEAD` has moved since.
    fn at<T>(&self, head: Option<&str>, f: impl FnOnce(&mut Kept) -> T) -> T {
        let mut kept = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if kept.head.as_deref() != head {
            *kept = Kept {
                head: head.map(str::to_string),
                ..Kept::default()
            };
        }
        f(&mut kept)
    }

    /// Forgets everything kept, as when which commits are believed changes.
    pub(super) fn clear(&self) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Kept::default();
    }

    pub(super) fn locks(&self, head: Option<&str>, path: &str) -> Option<Locks> {
        self.at(head, |kept| kept.locks.get(path).cloned())
    }

    pub(super) fn keep_locks(&self, head: Option<&str>, path: &str, locks: &Locks) {
        self.at(head, |kept| {
            if kept.locks.len() >= MAX_ENTRIES {
                kept.locks.clear();
            }
            kept.locks.insert(path.to_string(), locks.clone());
        });
    }

    pub(super) fn log(&self, head: Option<&str>, key: &LogKey) -> Option<Vec<HistoryEntry>> {
        self.at(head, |kept| kept.logs.get(key).cloned())
    }

    pub(super) fn keep_log(&self, head: Option<&str>, key: LogKey, rows: &[HistoryEntry]) {
        self.at(head, |kept| {
            if kept.logs.len() >= MAX_ENTRIES {
                kept.logs.clear();
            }
            kept.logs.insert(key, rows.to_vec());
        });
    }
}
