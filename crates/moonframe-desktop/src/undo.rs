//! One session-only history per owner and target. Never serialize a receipt.
//!
//! Document, layout and playback changes live in separate histories with
//! separate revisions, so a seek or new typing cannot invalidate, or be
//! reverted by, the undo of a layout edit. The owner supplies each inverse and
//! compares the revision again under its own lock as it applies it.
use {
    crate::{Error, InstanceId, OperationId, Revision, Snapshot, State, lock, valid_label},
    std::{
        collections::VecDeque,
        fmt,
        sync::{Arc, Mutex},
    },
    uuid::Uuid,
};

/// Receipts retained in each direction. Older ones become `Unavailable`.
const CAPACITY: usize = 32;

/// What a history reverts. A receipt never crosses from one to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryKind {
    // keep-sorted start
    Document,
    Layout,
    Playback,
    // keep-sorted end
}

/// How an inverse reaches its earlier state, declared by the trusted owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InverseEffect {
    // keep-sorted start
    /// Deletes an item. Refused.
    Delete,
    /// Acts outside this session, such as a sent message. Refused.
    External,
    /// Publishes only if the current bytes are the expected ones, and never
    /// into an occupied name.
    Guarded,
    /// Changes the owner's memory only.
    Memory,
    /// Replaces a file without comparing it. Refused.
    Overwrite,
    /// Moves an unchanged item back to a vacant name.
    Relocate,
    // keep-sorted end
}

impl InverseEffect {
    pub const fn is_safe(self) -> bool {
        matches!(self, Self::Guarded | Self::Memory | Self::Relocate)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UndoDirection {
    // keep-sorted start
    Redo,
    Undo,
    // keep-sorted end
}

/// The one thing a history covers. Its revision must not move for changes
/// that belong to another history.
pub trait UndoTarget: Send + Sync {
    fn revision(&self) -> Result<Revision, Error>;
}

/// Calls run on the worker that asked, with no history lock held.
pub trait Inverse: Send {
    fn effect(&self) -> InverseEffect;

    /// Preflight every item. Any failure refuses the whole undo.
    fn check(&self, expected: &Revision) -> Vec<ItemFailure>;

    /// Compare `expected` and apply as one step under the owner's lock.
    /// `Err` promises that nothing changed, and keeps the receipt. Report a
    /// change that stopped part way as [`Applied`] with its failures.
    fn apply(&mut self, expected: &Revision) -> Result<Applied, Error>;
}

/// One item that did not go back. `item` is a public label, never a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemFailure {
    pub item: String,
    pub code: Error,
}

impl ItemFailure {
    pub fn new(item: impl Into<String>, code: Error) -> Self {
        Self {
            item: item.into(),
            code,
        }
    }
}

pub struct Applied {
    /// The target's revision right after this change.
    pub revision: Revision,
    pub failures: Vec<ItemFailure>,
    /// Reverts exactly what this call did.
    pub redo: Option<Box<dyn Inverse>>,
    /// Finishes the items that failed, once they can succeed.
    pub remaining: Option<Box<dyn Inverse>>,
}

/// A finished change, recorded by the owner that made it.
pub struct Change {
    pub label: String,
    pub before: Revision,
    pub after: Revision,
    pub inverse: Box<dyn Inverse>,
}

/// Names one inverse in one live history. It carries no authority elsewhere
/// and ends with its history. It is deliberately not serializable.
#[derive(Clone, PartialEq, Eq)]
pub struct UndoReceipt {
    id: Uuid,
    history: Uuid,
    owner: InstanceId,
    kind: HistoryKind,
    op: OperationId,
    direction: UndoDirection,
    label: String,
}

impl UndoReceipt {
    pub fn owner(&self) -> &InstanceId {
        &self.owner
    }

    pub fn kind(&self) -> HistoryKind {
        self.kind
    }

    /// The operation that made the original change.
    pub fn operation(&self) -> OperationId {
        self.op
    }

    pub fn direction(&self) -> UndoDirection {
        self.direction
    }

    pub fn label(&self) -> &str {
        &self.label
    }
}

impl fmt::Debug for UndoReceipt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UndoReceipt")
            .field("kind", &self.kind)
            .field("direction", &self.direction)
            .finish_non_exhaustive()
    }
}

/// What an undo would do now. Checking changes nothing and grants nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoCheck {
    pub revision: Revision,
    pub failures: Vec<ItemFailure>,
}

impl UndoCheck {
    pub fn is_ready(&self) -> bool {
        self.failures.is_empty()
    }
}

/// An undo that ran. With failures it ran in part.
#[derive(Debug)]
pub struct UndoOutcome {
    pub revision: Revision,
    pub failures: Vec<ItemFailure>,
    /// Reverses this call: redo after an undo, undo after a redo.
    pub inverse: Option<UndoReceipt>,
    /// Retries only the items that failed.
    pub remaining: Option<UndoReceipt>,
}

impl UndoOutcome {
    pub fn is_complete(&self) -> bool {
        self.failures.is_empty()
    }
}

/// An undo that did not run. Nothing changed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{code}")]
pub struct UndoRefused {
    pub code: Error,
    /// The items that failed the preflight, if it got that far.
    pub failures: Vec<ItemFailure>,
}

impl From<Error> for UndoRefused {
    fn from(code: Error) -> Self {
        Self {
            code,
            failures: Vec::new(),
        }
    }
}

// Applying an entry takes the target from `after` back to the content that
// `before` named, under a new revision.
struct Entry {
    receipt: UndoReceipt,
    before: Revision,
    after: Revision,
    inverse: Box<dyn Inverse>,
}

// No owner code runs under this lock, not even an inverse's destructor. What
// leaves the history goes to a local declared before the guard, so that it is
// dropped after the lock is released.
#[derive(Default)]
struct Entries {
    undo: VecDeque<Entry>,
    redo: VecDeque<Entry>,
    running: bool,
    // Raised by every boundary, recorded change and undo that ran. Work that
    // left the lock compares it before touching the entries again.
    epoch: u64,
}

impl Entries {
    fn side(&mut self, direction: UndoDirection) -> &mut VecDeque<Entry> {
        match direction {
            UndoDirection::Redo => &mut self.redo,
            UndoDirection::Undo => &mut self.undo,
        }
    }

    /// Returns the entry that no longer fits. Drop it without the lock.
    #[must_use]
    fn push(&mut self, entry: Entry) -> Option<Entry> {
        let side = self.side(entry.receipt.direction);
        side.push_back(entry);
        (side.len() > CAPACITY).then(|| side.pop_front()).flatten()
    }

    fn idle(&self) -> Result<u64, Error> {
        if self.running {
            return Err(Error::Busy);
        }
        Ok(self.epoch)
    }
}

/// Owner-held undo and redo for one target. Dropping it ends every receipt.
pub struct UndoHistory {
    id: Uuid,
    owner: InstanceId,
    kind: HistoryKind,
    target: Arc<dyn UndoTarget>,
    entries: Mutex<Entries>,
}

// The entry is out of the history while an owner callback runs. A callback
// that panics loses its entry and leaves the history usable.
struct Turn<'a> {
    history: &'a UndoHistory,
    epoch: u64,
    index: usize,
    // Assume the target changed unless the entry came back untouched.
    changed: bool,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut entries = lock(&self.history.entries);
        entries.running = false;
        entries.epoch += u64::from(self.changed);
    }
}

impl Turn<'_> {
    fn put_back(mut self, entry: Entry) {
        self.changed = false;
        // Declared before the guard: a boundary may have retired this entry.
        let mut entry = Some(entry);
        let mut entries = lock(&self.history.entries);
        if entries.epoch == self.epoch
            && let Some(entry) = entry.take()
        {
            let side = entries.side(entry.receipt.direction);
            side.insert(self.index.min(side.len()), entry);
        }
    }
}

impl UndoHistory {
    pub fn new(owner: InstanceId, kind: HistoryKind, target: Arc<dyn UndoTarget>) -> Self {
        Self {
            id: Uuid::new_v4(),
            owner,
            kind,
            target,
            entries: Mutex::default(),
        }
    }

    pub fn kind(&self) -> HistoryKind {
        self.kind
    }

    /// Record a completed change that is still current. A refusal leaves the
    /// change in place, without an undo. `Stale` also covers a newer change,
    /// an undo or a boundary that got in while the target was being asked.
    pub fn record(&self, operation: &Snapshot, change: Change) -> Result<UndoReceipt, Error> {
        if operation.state != State::Completed
            || change.before == change.after
            || !valid_label(&change.label)
        {
            return Err(Error::Invalid);
        }
        let epoch = lock(&self.entries).idle()?;
        if !change.inverse.effect().is_safe() {
            return Err(Error::Unsupported);
        }
        if self.target.revision()? != change.after {
            return Err(Error::Stale);
        }
        let mut retired = Vec::new();
        let mut entries = lock(&self.entries);
        let now = entries.idle()?;
        if entries
            .undo
            .iter()
            .chain(&entries.redo)
            .any(|entry| entry.receipt.op == operation.op)
        {
            return Err(Error::Conflict);
        }
        if now != epoch {
            return Err(Error::Stale);
        }
        entries.epoch += 1;
        retired.extend(entries.redo.drain(..));
        // Something unrecorded happened in between, so nothing older applies.
        if entries
            .undo
            .back()
            .is_some_and(|last| last.after != change.before)
        {
            retired.extend(entries.undo.drain(..));
        }
        let receipt = self.issue(operation.op, UndoDirection::Undo, change.label);
        retired.extend(entries.push(Entry {
            receipt: receipt.clone(),
            before: change.before,
            after: change.after,
            inverse: change.inverse,
        }));
        Ok(receipt)
    }

    /// The live receipt for an operation, whichever direction it now goes.
    pub fn receipt(&self, operation: OperationId) -> Result<UndoReceipt, Error> {
        let entries = lock(&self.entries);
        entries.idle()?;
        entries
            .undo
            .iter()
            .chain(&entries.redo)
            .rev()
            .find(|entry| entry.receipt.op == operation)
            .map(|entry| entry.receipt.clone())
            .ok_or(Error::Unavailable)
    }

    /// The newest receipt in one direction, for a menu's Undo and Redo.
    pub fn latest(&self, direction: UndoDirection) -> Option<UndoReceipt> {
        lock(&self.entries)
            .side(direction)
            .back()
            .map(|entry| entry.receipt.clone())
    }

    /// Ask the owner whether this receipt would apply now.
    pub fn check(&self, receipt: &UndoReceipt) -> Result<UndoCheck, Error> {
        let (turn, entry) = self.take(receipt)?;
        let checked = self.current(&entry).map(|revision| UndoCheck {
            failures: entry.inverse.check(&revision),
            revision,
        });
        turn.put_back(entry);
        checked
    }

    /// Apply one receipt to the revision the caller last saw. A receipt is
    /// consumed only when the owner changed something.
    pub fn undo(
        &self,
        receipt: &UndoReceipt,
        expected: &Revision,
    ) -> Result<UndoOutcome, UndoRefused> {
        let (turn, mut entry) = self.take(receipt)?;
        match self.run(&mut entry, expected) {
            Ok(applied) => Ok(self.applied(&turn, entry, applied)),
            Err(refused) => {
                turn.put_back(entry);
                Err(refused)
            },
        }
    }

    /// Forget everything, after a reload, a resolved conflict or a change
    /// that cannot be reversed.
    pub fn boundary(&self) {
        let _retired = {
            let mut entries = lock(&self.entries);
            entries.epoch += 1;
            (
                std::mem::take(&mut entries.undo),
                std::mem::take(&mut entries.redo),
            )
        };
    }

    fn issue(&self, op: OperationId, direction: UndoDirection, label: String) -> UndoReceipt {
        UndoReceipt {
            id: Uuid::new_v4(),
            history: self.id,
            owner: self.owner.clone(),
            kind: self.kind,
            op,
            direction,
            label,
        }
    }

    fn take(&self, receipt: &UndoReceipt) -> Result<(Turn<'_>, Entry), Error> {
        if receipt.history != self.id {
            return Err(Error::Denied);
        }
        let mut entries = lock(&self.entries);
        let epoch = entries.idle()?;
        let side = entries.side(receipt.direction);
        let index = side
            .iter()
            .position(|entry| entry.receipt.id == receipt.id)
            .ok_or(Error::Unavailable)?;
        let entry = side.remove(index).ok_or(Error::Unavailable)?;
        entries.running = true;
        let turn = Turn {
            history: self,
            epoch,
            index,
            changed: true,
        };
        Ok((turn, entry))
    }

    fn current(&self, entry: &Entry) -> Result<Revision, Error> {
        let revision = self.target.revision()?;
        if revision != entry.after {
            return Err(Error::Stale);
        }
        Ok(revision)
    }

    fn run(&self, entry: &mut Entry, expected: &Revision) -> Result<Applied, UndoRefused> {
        if self.current(entry)? != *expected {
            return Err(Error::Stale.into());
        }
        let failures = entry.inverse.check(expected);
        if let Some(first) = failures.first() {
            return Err(UndoRefused {
                code: first.code,
                failures,
            });
        }
        Ok(entry.inverse.apply(expected)?)
    }

    fn applied(&self, turn: &Turn<'_>, entry: Entry, applied: Applied) -> UndoOutcome {
        let Entry {
            receipt,
            before,
            after,
            ..
        } = entry;
        let opposite = match receipt.direction {
            UndoDirection::Redo => UndoDirection::Undo,
            UndoDirection::Undo => UndoDirection::Redo,
        };
        let now = applied.revision;
        // Never offer an unsafe way back, and ask before taking the lock.
        let safe = |inverse: Option<Box<dyn Inverse>>| inverse.filter(|way| way.effect().is_safe());
        let mut redo = safe(applied.redo);
        let mut remaining = safe(applied.remaining);
        let mut retired = Vec::new();
        let mut entries = lock(&self.entries);
        let live = entries.epoch == turn.epoch;
        // The content `before` named is current again under a new revision, so
        // the next older receipt applies to that. A partial undo gets there
        // only once its remaining items succeed.
        if live && applied.failures.is_empty() {
            for older in entries.side(receipt.direction) {
                if older.after == before {
                    older.after = now.clone();
                }
            }
        }
        let mut keep = |inverse: &mut Option<Box<dyn Inverse>>, direction, before| {
            // After a boundary it stays with the caller, outside the lock.
            let inverse = live.then(|| inverse.take()).flatten()?;
            let next = self.issue(receipt.op, direction, receipt.label.clone());
            retired.extend(entries.push(Entry {
                receipt: next.clone(),
                before,
                after: now.clone(),
                inverse,
            }));
            Some(next)
        };
        let remaining = keep(&mut remaining, receipt.direction, before);
        let inverse = keep(&mut redo, opposite, after);
        UndoOutcome {
            revision: now,
            failures: applied.failures,
            inverse,
            remaining,
        }
    }
}
