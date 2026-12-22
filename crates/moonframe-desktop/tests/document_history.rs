//! The owner's receipts apply only to one live draft. Saving, a second
//! document, external writers and a restored window each have their own life.
#![allow(clippy::unwrap_used)]
use {
    moonframe_desktop::{
        DocumentHistory, DocumentState, Documents, Error, FileDocuments, HostId, InstanceId, Kind,
        ProviderId, UndoDirection,
    },
    std::{fs, sync::Arc},
};

fn documents(store: Arc<FileDocuments>) -> Documents {
    Documents::new(
        HostId::random(),
        ProviderId::random(),
        Kind::text(),
        store,
        None,
    )
}

#[test]
fn save_keeps_receipts_but_undo_and_redo_only_edit_the_draft() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sleeve.txt");
    let store = Arc::new(FileDocuments::new());
    let docs = documents(store.clone());
    let draft = docs.create().unwrap();
    let initial = draft.snapshot();
    store.bind(initial.document, &path);
    let edits = DocumentHistory::new(InstanceId::random(), draft.clone());
    let history = edits.history();
    let first = edits.edit(initial.edit, b"Pacific".to_vec()).unwrap();
    let second = edits.edit(first.edit, b"Pacific / 01".to_vec()).unwrap();
    let first = first.receipt.unwrap();
    let second = second.receipt.unwrap();
    let checked = history.check(&second).unwrap();
    assert_eq!(draft.save(None).unwrap().state, DocumentState::Clean);
    let undo = history.undo(&second, &checked.revision).unwrap();
    assert_eq!(draft.content().1.as_slice(), b"Pacific");
    assert_eq!(draft.snapshot().state, DocumentState::Dirty);
    assert_eq!(
        undo.inverse.as_ref().unwrap().direction(),
        UndoDirection::Redo
    );
    let again = history.undo(&first, &undo.revision).unwrap();
    assert!(draft.content().1.is_empty());
    let redo = history
        .undo(&again.inverse.unwrap(), &again.revision)
        .unwrap();
    assert_eq!(draft.content().1.as_slice(), b"Pacific");
    history
        .undo(&undo.inverse.unwrap(), &redo.revision)
        .unwrap();
    assert_eq!(draft.content().1.as_slice(), b"Pacific / 01");
    assert_eq!(fs::read(path).unwrap(), b"Pacific / 01");
}

#[test]
fn stale_or_foreign_receipts_never_discard_typing_or_reach_a_reopened_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sleeve.txt");
    let store = Arc::new(FileDocuments::new());
    let docs = documents(store.clone());
    let draft = docs.create().unwrap();
    store.bind(draft.snapshot().document, &path);
    let owner = InstanceId::random();
    let edits = DocumentHistory::new(owner.clone(), draft.clone());
    let change = edits
        .edit(draft.snapshot().edit, b"take one".to_vec())
        .unwrap();
    let receipt = change.receipt.unwrap();
    let checked = edits.history().check(&receipt).unwrap();
    let other = DocumentHistory::new(owner.clone(), docs.create().unwrap());
    assert_eq!(other.history().check(&receipt), Err(Error::Denied));
    draft.edit(change.edit, b"take two".to_vec()).unwrap();
    assert_eq!(
        edits
            .history()
            .undo(&receipt, &checked.revision)
            .unwrap_err()
            .code,
        Error::Stale
    );
    assert!(matches!(
        edits.edit(change.edit, Vec::new()),
        Err(Error::Conflict)
    ));
    assert_eq!(draft.content().1.as_slice(), b"take two");
    draft.save(None).unwrap();
    let reference = draft.reference().unwrap();
    let latest = edits
        .edit(draft.snapshot().edit, b"discard this".to_vec())
        .unwrap()
        .receipt
        .unwrap();
    draft.close(true).unwrap();
    assert_eq!(edits.history().check(&latest), Err(Error::Stale));
    let reopened = docs.open(&reference).unwrap();
    let fresh = DocumentHistory::new(owner, reopened.clone());
    assert_eq!(fresh.history().check(&latest), Err(Error::Denied));
    assert!(fresh.history().latest(UndoDirection::Undo).is_none());
    assert_eq!(reopened.content().1.as_slice(), b"take two");
}
