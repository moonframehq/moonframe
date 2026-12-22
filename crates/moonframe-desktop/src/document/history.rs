//! Optional in-memory undo for a single open draft. No operation here calls
//! the document store or captures a file permission.

use {
    super::{Document, EditRevision, Error, Revision},
    crate::{
        Applied, Change, HistoryKind, InstanceId, Inverse, InverseEffect, ItemFailure, OperationId,
        Snapshot, UndoHistory, UndoReceipt, UndoTarget,
    },
    std::sync::Arc,
};

/// Keep one of these beside the open document. Drop it on close or recovery.
/// Each edit keeps a reference to the old draft in memory. Use it for bounded,
/// deliberate changes such as replacing a selection, not every keystroke.
pub struct DocumentHistory {
    document: Document,
    history: UndoHistory,
}

/// A successful edit. Receipt creation is separate because a concurrent edit
/// can supersede this one before the receipt is recorded. Never retry the edit
/// just because the receipt failed.
pub struct DocumentChange {
    pub edit: EditRevision,
    pub receipt: Result<UndoReceipt, Error>,
}

impl DocumentHistory {
    pub fn new(owner: InstanceId, document: Document) -> Self {
        let target = Arc::new(DraftTarget(document.clone()));
        Self {
            document,
            history: UndoHistory::new(owner, HistoryKind::Document, target),
        }
    }

    /// The owner's session-only history. Check each receipt immediately before
    /// applying it. A saved file revision is never an undo revision.
    pub fn history(&self) -> &UndoHistory {
        &self.history
    }

    /// Replace the draft, recording an inverse only for this exact edit.
    pub fn edit(&self, expected: EditRevision, content: Vec<u8>) -> Result<DocumentChange, Error> {
        let (edit, previous) = self.document.replace_draft(expected, Arc::new(content))?;
        let receipt = self
            .history
            .record(&Snapshot::completed(OperationId::random()), Change {
                label: "Edit document".to_owned(),
                before: Revision::from_edit(expected),
                after: Revision::from_edit(edit),
                inverse: Box::new(RestoreDraft {
                    document: self.document.clone(),
                    content: previous,
                }),
            });
        Ok(DocumentChange { edit, receipt })
    }
}

struct DraftTarget(Document);

impl UndoTarget for DraftTarget {
    fn revision(&self) -> Result<Revision, Error> {
        Ok(Revision::from_edit(self.0.live()?.edit))
    }
}

struct RestoreDraft {
    document: Document,
    content: Arc<Vec<u8>>,
}

impl Inverse for RestoreDraft {
    fn effect(&self) -> InverseEffect {
        InverseEffect::Memory
    }

    fn check(&self, _: &Revision) -> Vec<ItemFailure> {
        // UndoHistory already checked the target. There are no other items.
        Vec::new()
    }

    fn apply(&mut self, expected: &Revision) -> Result<Applied, Error> {
        // Undoing another edit can restore the same content under a newer
        // revision. Use the checked revision supplied for this turn.
        let expected = expected.as_str().parse().map_err(|_| Error::Invalid)?;
        let (edit, previous) = self
            .document
            .replace_draft(expected, self.content.clone())?;
        Ok(Applied {
            revision: Revision::from_edit(edit),
            failures: Vec::new(),
            redo: Some(Box::new(Self {
                document: self.document.clone(),
                content: previous,
            })),
            remaining: None,
        })
    }
}
