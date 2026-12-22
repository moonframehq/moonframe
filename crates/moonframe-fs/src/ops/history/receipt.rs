//! The same checked moves as the provider's own history, held by a host.
use {
    crate::ops::{
        history::{Blocked, Change, changes},
        transfer::rename_exclusive,
    },
    std::path::PathBuf,
};

/// The way back for a batch of moves that already happened. Keep it in
/// memory: the identities it compares mean nothing after a restart.
pub struct Relocation(Vec<Change>);

/// One item left where it is. `name` is its file name alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unmoved {
    pub name: String,
    pub reason: Blocked,
}

pub struct Returned {
    /// Moves the returned items forward again.
    pub redo: Option<Relocation>,
    /// The items that stayed, to try again.
    pub remaining: Option<Relocation>,
    pub failures: Vec<Unmoved>,
}

impl Unmoved {
    fn new(change: &Change, reason: Blocked) -> Self {
        Self {
            name: change
                .current
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            reason,
        }
    }
}

impl Relocation {
    /// Take the actual `(old, new)` names right after moving. None when an
    /// item has gone already or crossed to another volume.
    pub fn of(moves: &[(PathBuf, PathBuf)]) -> Option<Self> {
        changes(moves).map(Self)
    }

    /// Items that could not go back now. Run on a worker.
    pub fn check(&self) -> Vec<Unmoved> {
        self.0
            .iter()
            .filter_map(|change| Some(Unmoved::new(change, change.blocked()?)))
            .collect()
    }

    /// Move each item back, last one first, checking it again right before.
    /// Never replaces an existing entry. A failed item does not stop the rest.
    pub fn undo(self) -> Returned {
        let (mut done, mut left, mut failures) = (Vec::new(), Vec::new(), Vec::new());
        for mut change in self.0.into_iter().rev() {
            let blocked = change.blocked().or_else(|| {
                rename_exclusive(&change.current, &change.previous)
                    .err()
                    .map(|_| Blocked::Failed)
            });
            if let Some(reason) = blocked {
                failures.push(Unmoved::new(&change, reason));
                left.push(change);
            } else {
                change.turn();
                done.push(change);
            }
        }
        left.reverse();
        let batch = |items: Vec<Change>| (!items.is_empty()).then_some(Self(items));
        Returned {
            redo: batch(done),
            remaining: batch(left),
            failures,
        }
    }
}
