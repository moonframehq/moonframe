//! One project, one setting, two values. This target is private to the
//! window controller. No client or background task shares its history.
use {
    moonframe_desktop::{
        Applied, Change, Error, HistoryKind, InstanceId, Inverse, InverseEffect, ItemFailure,
        OperationId, Revision, Snapshot, UndoHistory, UndoReceipt, UndoTarget,
    },
    std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

// Even versions are roomy, odd ones compact. Returning to roomy never
// resurrects a previous revision.
#[derive(Default)]
struct Rows(AtomicU64);

impl Rows {
    fn version(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn advance(&self, version: u64) -> Result<Revision, Error> {
        let next = version.checked_add(1).ok_or(Error::Unavailable)?;
        let revision = Revision::new(next.to_string())?;
        self.0
            .compare_exchange(version, next, Ordering::Relaxed, Ordering::Relaxed)
            .map_err(|_| Error::Stale)?;
        Ok(revision)
    }
}

impl UndoTarget for Rows {
    fn revision(&self) -> Result<Revision, Error> {
        Revision::new(self.version().to_string())
    }
}

struct Restore(Arc<Rows>);

impl Inverse for Restore {
    fn effect(&self) -> InverseEffect {
        InverseEffect::Memory
    }

    fn check(&self, expected: &Revision) -> Vec<ItemFailure> {
        if self.0.revision().as_ref() == Ok(expected) {
            vec![]
        } else {
            vec![ItemFailure::new("Cabinet rows", Error::Stale)]
        }
    }

    fn apply(&mut self, expected: &Revision) -> Result<Applied, Error> {
        let version = expected.as_str().parse().map_err(|_| Error::Invalid)?;
        Ok(Applied {
            revision: self.0.advance(version)?,
            failures: vec![],
            redo: None,
            remaining: None,
        })
    }
}

pub(super) struct Project {
    rows: Arc<Rows>,
    history: UndoHistory,
    receipt: Option<UndoReceipt>,
}

impl Project {
    pub(super) fn new() -> Result<Self, Error> {
        let rows = Arc::new(Rows::default());
        let history = UndoHistory::new(
            InstanceId::new("cabinet")?,
            HistoryKind::Layout,
            rows.clone(),
        );
        Ok(Self {
            rows,
            history,
            receipt: None,
        })
    }

    pub(super) fn version(&self) -> u64 {
        self.rows.version()
    }

    pub(super) fn publish(&mut self, version: u64) -> Result<(), Error> {
        if version != self.version() {
            return Err(Error::Stale);
        }
        if version % 2 == 1 {
            let receipt = self.receipt.as_ref().ok_or(Error::Unavailable)?;
            let check = self.history.check(receipt)?;
            if !check.is_ready() {
                return Err(Error::Stale);
            }
            let result = self
                .history
                .undo(receipt, &check.revision)
                .map_err(|e| e.code)?;
            self.receipt = None;
            if !result.is_complete() || result.revision != self.rows.revision()? {
                return Err(Error::Unavailable);
            }
        } else {
            let before = self.rows.revision()?;
            let after = self.rows.advance(version)?;
            let change = Change {
                label: "Cabinet rows".into(),
                before,
                after,
                inverse: Box::new(Restore(self.rows.clone())),
            };
            self.receipt = Some(
                self.history
                    .record(&Snapshot::completed(OperationId::random()), change)?,
            );
        }
        Ok(())
    }
}
