//! Provider-side keyed edits. Publish a successful result with
//! `host.publish(snapshot.into())`, or embed it in a Data map. Each result
//! stands alone even if latest-only delivery drops every earlier publication.

use {
    moonframe_core::{Data, ListSource, SharedList},
    std::{collections::HashMap, fmt, sync::Arc},
};

#[cfg(test)]
mod tests;

/// Positions are zero-based in the result of this individual edit.
/// Keys are provider metadata. Include the ID in the value if views need it.
pub enum Edit {
    // keep-sorted start
    Append { key: String, value: Data },
    Insert { at: usize, key: String, value: Data },
    Move { key: String, to: usize },
    Remove { key: String },
    Update { key: String, value: Data },
    // keep-sorted end
}

/// No changes have been committed. Fetch an authoritative snapshot and
/// call [Collection::reset] against the current local revision to resync.
#[derive(Debug, PartialEq, Eq)]
pub enum Rejected {
    // keep-sorted start
    Duplicate(String),
    Missing(String),
    NonIncreasing { current: u64, next: u64 },
    OutOfBounds(usize),
    Stale { current: u64, base: u64 },
    // keep-sorted end
}

impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "collection edit rejected: {self:?}")
    }
}

impl std::error::Error for Rejected {}

/// Single writer, initially empty at revision zero. Keep one per stream.
/// Values (including any nested virtual lists) should be immutable.
#[derive(Default)]
pub struct Collection {
    rows: Arc<Rows>,
    positions: HashMap<Arc<str>, usize>,
}

impl Collection {
    /// O(1). Repeated reads at the same revision compare equal.
    pub fn snapshot(&self) -> SharedList {
        SharedList::new(self.rows.clone())
    }

    pub fn revision(&self) -> u64 {
        self.rows.revision
    }

    fn check(&self, base: u64, next: u64) -> Result<(), Rejected> {
        let current = self.revision();
        if current != base {
            return Err(Rejected::Stale { current, base });
        }
        if next <= current {
            return Err(Rejected::NonIncreasing { current, next });
        }
        Ok(())
    }

    /// Replace all rows, including for recovery. A late resync cannot
    /// overwrite edits committed since the resync was requested.
    pub fn reset(
        &mut self,
        base: u64,
        next: u64,
        items: impl IntoIterator<Item = (String, Data)>,
    ) -> Result<SharedList, Rejected> {
        self.check(base, next)?;
        let mut rows = Rows {
            revision: next,
            ..Rows::default()
        };
        let items = items.into_iter();
        let mut positions = HashMap::with_capacity(items.size_hint().0);
        for (key, value) in items {
            let key: Arc<str> = key.into();
            if positions.insert(key.clone(), rows.len).is_some() {
                return Err(Rejected::Duplicate(key.to_string()));
            }
            rows.push(Arc::new(Row { key, value }));
        }
        self.positions = positions;
        self.rows = Arc::new(rows);
        Ok(self.snapshot())
    }

    /// Apply in order against exactly `base`. The provider assigns a strictly
    /// newer revision (gaps allowed for coalesced batches).
    pub fn apply(
        &mut self,
        base: u64,
        next: u64,
        edits: impl IntoIterator<Item = Edit>,
    ) -> Result<SharedList, Rejected> {
        self.check(base, next)?;
        let mut rows = (*self.rows).clone();
        rows.revision = next;
        // Shadow only displaced keys until the whole batch validates.
        // A tombstone must hide the original index even within this batch.
        let mut changes = HashMap::<Arc<str>, Option<usize>>::new();
        for edit in edits {
            let position = |key: &str| {
                changes
                    .get(key)
                    .copied()
                    .unwrap_or_else(|| self.positions.get(key).copied())
            };
            match edit {
                Edit::Update { key, value } => {
                    let at = position(&key).ok_or(Rejected::Missing(key))?;
                    let key = rows.row(at).key.clone();
                    *rows.slot(at) = Arc::new(Row { key, value });
                },
                Edit::Remove { key } => {
                    let at = position(&key).ok_or(Rejected::Missing(key))?;
                    changes.insert(rows.row(at).key.clone(), None);
                    for i in at..rows.len - 1 {
                        rows.shift(i + 1, i, &mut changes);
                    }
                    rows.pop();
                },
                Edit::Move { key, to } => {
                    let from = position(&key).ok_or(Rejected::Missing(key))?;
                    if to >= rows.len {
                        return Err(Rejected::OutOfBounds(to));
                    }
                    rows.relocate(from, to, &mut changes);
                },
                Edit::Insert { at, key, value } => {
                    if position(&key).is_some() {
                        return Err(Rejected::Duplicate(key));
                    }
                    if at > rows.len {
                        return Err(Rejected::OutOfBounds(at));
                    }
                    let from = rows.len;
                    rows.push(Arc::new(Row {
                        key: key.into(),
                        value,
                    }));
                    rows.relocate(from, at, &mut changes);
                },
                Edit::Append { key, value } => {
                    if position(&key).is_some() {
                        return Err(Rejected::Duplicate(key));
                    }
                    let key: Arc<str> = key.into();
                    changes.insert(key.clone(), Some(rows.len));
                    rows.push(Arc::new(Row { key, value }));
                },
            }
        }
        for (key, at) in changes {
            if let Some(at) = at {
                self.positions.insert(key, at);
            } else {
                self.positions.remove(&key);
            }
        }
        self.rows = Arc::new(rows);
        Ok(self.snapshot())
    }
}

const PAGE: usize = 256;

struct Row {
    key: Arc<str>,
    value: Data,
}

#[derive(Clone, Default)]
struct Rows {
    revision: u64,
    len: usize,
    pages: Vec<Arc<Vec<Arc<Row>>>>,
}

impl Rows {
    fn row(&self, i: usize) -> &Arc<Row> {
        &self.pages[i / PAGE][i % PAGE]
    }

    fn slot(&mut self, i: usize) -> &mut Arc<Row> {
        &mut Arc::make_mut(&mut self.pages[i / PAGE])[i % PAGE]
    }

    fn push(&mut self, row: Arc<Row>) {
        if self.len.is_multiple_of(PAGE) {
            self.pages.push(Arc::new(Vec::with_capacity(PAGE)));
        }
        Arc::make_mut(&mut self.pages[self.len / PAGE]).push(row);
        self.len += 1;
    }

    fn pop(&mut self) {
        self.len -= 1;
        if self.len.is_multiple_of(PAGE) {
            self.pages.pop();
        } else {
            Arc::make_mut(&mut self.pages[self.len / PAGE]).pop();
        }
    }

    fn shift(&mut self, from: usize, to: usize, changes: &mut HashMap<Arc<str>, Option<usize>>) {
        let row = self.row(from).clone();
        changes.insert(row.key.clone(), Some(to));
        *self.slot(to) = row;
    }

    fn relocate(&mut self, from: usize, to: usize, changes: &mut HashMap<Arc<str>, Option<usize>>) {
        let row = self.row(from).clone();
        for i in from..to {
            self.shift(i + 1, i, changes);
        }
        for i in (to..from).rev() {
            self.shift(i, i + 1, changes);
        }
        changes.insert(row.key.clone(), Some(to));
        *self.slot(to) = row;
    }
}

impl fmt::Debug for Rows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rows")
            .field("revision", &self.revision)
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl ListSource for Rows {
    fn len(&self) -> usize {
        self.len
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn get(&self, index: usize) -> Option<Data> {
        (index < self.len).then(|| self.row(index).value.clone())
    }

    fn field(&self, index: usize, key: &str) -> Option<Data> {
        if index >= self.len {
            return None;
        }
        self.row(index).value.get(key).cloned()
    }
}
