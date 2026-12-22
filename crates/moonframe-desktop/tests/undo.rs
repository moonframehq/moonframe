//! Separate histories, revision checks, redo and partial results. The file
//! cases use the filesystem crate's own checked moves in a real folder.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use {
    moonframe_desktop::{
        Applied, Change, Error, HistoryKind, InstanceId, Inverse, InverseEffect, ItemFailure,
        OperationId, Revision, Snapshot, State, UndoDirection, UndoHistory, UndoTarget,
    },
    moonframe_fs::undo::{Blocked, Relocation, Unmoved},
    std::{
        fs,
        path::PathBuf,
        sync::{Arc, Mutex, mpsc},
        thread,
    },
};

/// A value under a counter, as an editor or a layout owner would keep it.
struct Cell(Mutex<(u64, String)>);

fn revision(n: u64) -> Revision {
    Revision::new(n.to_string()).unwrap()
}

impl Cell {
    fn new(value: &str) -> Arc<Self> {
        Arc::new(Self(Mutex::new((1, value.into()))))
    }

    fn value(&self) -> String {
        self.0.lock().unwrap().1.clone()
    }

    fn set(&self, value: &str) -> (Revision, Revision, String) {
        let mut cell = self.0.lock().unwrap();
        let before = revision(cell.0);
        cell.0 += 1;
        let old = std::mem::replace(&mut cell.1, value.into());
        (before, revision(cell.0), old)
    }
}

impl UndoTarget for Cell {
    fn revision(&self) -> Result<Revision, Error> {
        Ok(revision(self.0.lock().unwrap().0))
    }
}

struct Restore {
    cell: Arc<Cell>,
    value: String,
    effect: InverseEffect,
}

impl Inverse for Restore {
    fn effect(&self) -> InverseEffect {
        self.effect
    }

    fn check(&self, _: &Revision) -> Vec<ItemFailure> {
        Vec::new()
    }

    fn apply(&mut self, expected: &Revision) -> Result<Applied, Error> {
        let mut cell = self.cell.0.lock().unwrap();
        if revision(cell.0) != *expected {
            return Err(Error::Stale);
        }
        cell.0 += 1;
        let old = std::mem::replace(&mut cell.1, self.value.clone());
        Ok(Applied {
            revision: revision(cell.0),
            failures: Vec::new(),
            redo: Some(Box::new(Self {
                cell: self.cell.clone(),
                value: old,
                effect: self.effect,
            })),
            remaining: None,
        })
    }
}

fn history(owner: &str, kind: HistoryKind, target: Arc<dyn UndoTarget>) -> UndoHistory {
    UndoHistory::new(InstanceId::new(owner).unwrap(), kind, target)
}

fn done() -> Snapshot {
    Snapshot::completed(OperationId::random())
}

fn edit(cell: &Arc<Cell>, value: &str, effect: InverseEffect) -> Change {
    let (before, after, old) = cell.set(value);
    Change {
        label: "Edit".into(),
        before,
        after,
        inverse: Box::new(Restore {
            cell: cell.clone(),
            value: old,
            effect,
        }),
    }
}

#[test]
fn layout_undo_survives_a_seek_and_typing() {
    let (layout, position, text) = (Cell::new("24"), Cell::new("0"), Cell::new(""));
    let layouts = history("player", HistoryKind::Layout, layout.clone());
    let seeks = history("player", HistoryKind::Playback, position.clone());
    let edits = history("player", HistoryKind::Document, text.clone());

    let spacing = layouts
        .record(&done(), edit(&layout, "8", InverseEffect::Memory))
        .unwrap();
    let shown = layouts.check(&spacing).unwrap().revision;
    let seek = seeks
        .record(&done(), edit(&position, "4410", InverseEffect::Memory))
        .unwrap();
    let typed = edits
        .record(&done(), edit(&text, "Take 2", InverseEffect::Memory))
        .unwrap();

    // No history accepts another's receipt, even for the same owner.
    assert_eq!(layouts.check(&seek), Err(Error::Denied));
    assert_eq!(
        edits.undo(&spacing, &shown).unwrap_err().code,
        Error::Denied
    );

    let undone = layouts.undo(&spacing, &shown).unwrap();
    assert!(undone.is_complete());
    assert_eq!(
        (layout.value(), position.value(), text.value()),
        ("24".into(), "4410".into(), "Take 2".into())
    );
    assert!(seeks.check(&seek).unwrap().is_ready());
    assert!(edits.check(&typed).unwrap().is_ready());

    // A receipt works once. Redo is another receipt for the same operation.
    assert_eq!(
        layouts.undo(&spacing, &undone.revision).unwrap_err().code,
        Error::Unavailable
    );
    let redo = undone.inverse.unwrap();
    assert_eq!(redo.direction(), UndoDirection::Redo);
    assert_eq!(redo.operation(), spacing.operation());
    let redone = layouts.undo(&redo, &undone.revision).unwrap();
    assert_eq!(layout.value(), "8");
    layouts
        .undo(&redone.inverse.unwrap(), &redone.revision)
        .unwrap();
    assert_eq!(layout.value(), "24");
}

#[test]
fn a_chain_goes_back_and_forward_in_order() {
    let cell = Cell::new("a");
    let edits = history("notes", HistoryKind::Document, cell.clone());
    let mut receipts = Vec::new();
    for value in ["b", "c", "d"] {
        receipts.push(
            edits
                .record(&done(), edit(&cell, value, InverseEffect::Memory))
                .unwrap(),
        );
    }
    // An older change cannot be pulled out from under a newer one.
    assert_eq!(edits.check(&receipts[0]), Err(Error::Stale));
    for (direction, values) in [
        (UndoDirection::Undo, ["c", "b", "a"]),
        (UndoDirection::Redo, ["b", "c", "d"]),
        (UndoDirection::Undo, ["c", "b", "a"]),
    ] {
        for value in values {
            let next = edits.latest(direction).unwrap();
            let now = edits.check(&next).unwrap().revision;
            edits.undo(&next, &now).unwrap();
            assert_eq!(cell.value(), value);
        }
        assert!(edits.latest(direction).is_none());
    }
    // New work drops the redo side.
    edits
        .record(&done(), edit(&cell, "z", InverseEffect::Memory))
        .unwrap();
    assert!(edits.latest(UndoDirection::Redo).is_none());
}

#[test]
fn stale_foreign_and_expired_receipts_change_nothing() {
    let cell = Cell::new("a");
    let edits = history("notes", HistoryKind::Document, cell.clone());
    let operation = done();
    let receipt = edits
        .record(&operation, edit(&cell, "b", InverseEffect::Memory))
        .unwrap();
    assert_eq!(edits.receipt(operation.op).unwrap(), receipt);
    let seen = edits.check(&receipt).unwrap().revision;

    // The caller looked at an older revision than the one it would undo.
    let refused = edits.undo(&receipt, &revision(1)).unwrap_err();
    assert_eq!(refused.code, Error::Stale);

    // A restarted owner with the same name never honours old receipts.
    let restarted = history("notes", HistoryKind::Document, cell.clone());
    assert_eq!(
        restarted.undo(&receipt, &seen).unwrap_err().code,
        Error::Denied
    );

    // An unrecorded edit makes the receipt stale, and recording past the gap
    // drops it.
    cell.set("c");
    assert_eq!(edits.undo(&receipt, &seen).unwrap_err().code, Error::Stale);
    edits
        .record(&done(), edit(&cell, "d", InverseEffect::Memory))
        .unwrap();
    assert_eq!(edits.check(&receipt), Err(Error::Unavailable));
    assert_eq!(cell.value(), "d");

    let last = edits.latest(UndoDirection::Undo).unwrap();
    edits.boundary();
    assert_eq!(edits.check(&last), Err(Error::Unavailable));
}

#[test]
fn only_completed_current_safe_changes_get_a_receipt() {
    let cell = Cell::new("a");
    let edits = history("notes", HistoryKind::Document, cell.clone());
    for effect in [
        InverseEffect::Delete,
        InverseEffect::External,
        InverseEffect::Overwrite,
    ] {
        assert_eq!(
            edits.record(&done(), edit(&cell, "b", effect)),
            Err(Error::Unsupported)
        );
    }
    for state in [
        State::Accepted,
        State::Running,
        State::Failed,
        State::Cancelled,
        State::Unknown,
    ] {
        let unfinished = Snapshot { state, ..done() };
        assert_eq!(
            edits.record(&unfinished, edit(&cell, "c", InverseEffect::Memory)),
            Err(Error::Invalid)
        );
    }
    let late = edit(&cell, "d", InverseEffect::Memory);
    cell.set("e");
    assert_eq!(edits.record(&done(), late), Err(Error::Stale));

    let operation = done();
    edits
        .record(&operation, edit(&cell, "f", InverseEffect::Memory))
        .unwrap();
    assert_eq!(
        edits.record(&operation, edit(&cell, "g", InverseEffect::Memory)),
        Err(Error::Conflict)
    );
}

/// Blocks inside `apply` until told to go on.
struct Slow {
    inner: Restore,
    entered: mpsc::Sender<()>,
    go: mpsc::Receiver<()>,
}

impl Inverse for Slow {
    fn effect(&self) -> InverseEffect {
        InverseEffect::Memory
    }

    fn check(&self, _: &Revision) -> Vec<ItemFailure> {
        Vec::new()
    }

    fn apply(&mut self, expected: &Revision) -> Result<Applied, Error> {
        self.entered.send(()).unwrap();
        self.go.recv().unwrap();
        self.inner.apply(expected)
    }
}

#[test]
fn one_undo_runs_at_a_time_and_a_boundary_outlives_it() {
    let cell = Cell::new("a");
    let edits = Arc::new(history("notes", HistoryKind::Document, cell.clone()));
    let (entered, waiting) = mpsc::channel();
    let (resume, go) = mpsc::channel();
    let (before, after, old) = cell.set("b");
    let receipt = edits
        .record(&done(), Change {
            label: "Edit".into(),
            before,
            after: after.clone(),
            inverse: Box::new(Slow {
                inner: Restore {
                    cell: cell.clone(),
                    value: old,
                    effect: InverseEffect::Memory,
                },
                entered,
                go,
            }),
        })
        .unwrap();
    let worker = {
        let (edits, receipt, after) = (edits.clone(), receipt.clone(), after.clone());
        thread::spawn(move || edits.undo(&receipt, &after))
    };
    waiting.recv().unwrap();
    assert_eq!(edits.undo(&receipt, &after).unwrap_err().code, Error::Busy);
    assert_eq!(edits.check(&receipt), Err(Error::Busy));
    edits.boundary();
    resume.send(()).unwrap();
    let undone = worker.join().unwrap().unwrap();
    assert!(undone.inverse.is_none());
    assert_eq!(cell.value(), "a");
    assert!(edits.latest(UndoDirection::Redo).is_none());
}

/// The host's adapter over the filesystem crate's checked moves.
struct MoveBack {
    files: Arc<Cell>,
    moves: Option<Relocation>,
    // Stands in for another process acting between the check and the move.
    race: Option<PathBuf>,
}

fn failures(items: Vec<Unmoved>) -> Vec<ItemFailure> {
    items
        .into_iter()
        .map(|item| {
            let code = match item.reason {
                Blocked::Changed | Blocked::Folder => Error::Stale,
                Blocked::Occupied => Error::Conflict,
                Blocked::Failed => Error::Unavailable,
            };
            ItemFailure::new(item.name, code)
        })
        .collect()
}

impl Inverse for MoveBack {
    fn effect(&self) -> InverseEffect {
        InverseEffect::Relocate
    }

    fn check(&self, _: &Revision) -> Vec<ItemFailure> {
        self.moves
            .as_ref()
            .map(|moves| failures(moves.check()))
            .unwrap_or_default()
    }

    fn apply(&mut self, expected: &Revision) -> Result<Applied, Error> {
        let mut files = self.files.0.lock().unwrap();
        if revision(files.0) != *expected {
            return Err(Error::Stale);
        }
        if let Some(path) = self.race.take() {
            fs::write(path, "theirs").unwrap();
        }
        let moved = self.moves.take().ok_or(Error::Unavailable)?.undo();
        files.0 += 1;
        let next = |moves| {
            Box::new(Self {
                files: self.files.clone(),
                moves: Some(moves),
                race: None,
            }) as Box<dyn Inverse>
        };
        Ok(Applied {
            revision: revision(files.0),
            failures: failures(moved.failures),
            redo: moved.redo.map(next),
            remaining: moved.remaining.map(next),
        })
    }
}

fn read(path: &PathBuf) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn file_undo_refuses_changed_items_and_reports_a_partial_result() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    let moves = [(path("a"), path("a2")), (path("b"), path("b2"))];
    for (old, new) in &moves {
        fs::write(old, "mine").unwrap();
        fs::rename(old, new).unwrap();
    }
    let files = Cell::new("");
    let renames = history("cabinet", HistoryKind::Document, files.clone());
    let (before, after, _) = files.set("");
    let receipt = renames
        .record(&done(), Change {
            label: "Rename 2 items".into(),
            before,
            after: after.clone(),
            inverse: Box::new(MoveBack {
                files: files.clone(),
                moves: Relocation::of(&moves),
                race: Some(path("a")),
            }),
        })
        .unwrap();

    // Something took an old name. Neither item moves and nothing is replaced.
    fs::write(path("b"), "new").unwrap();
    let refused = renames.undo(&receipt, &after).unwrap_err();
    assert_eq!(refused.failures, [ItemFailure::new("b2", Error::Conflict)]);
    assert_eq!(
        (read(&path("b")), read(&path("a2"))),
        ("new".into(), "mine".into())
    );
    fs::remove_file(path("b")).unwrap();

    // Now it happens after the check. One item returns and one is reported.
    let partial = renames.undo(&receipt, &after).unwrap();
    assert!(!partial.is_complete());
    assert_eq!(partial.failures, [ItemFailure::new("a2", Error::Conflict)]);
    assert_eq!(
        (read(&path("a")), read(&path("a2"))),
        ("theirs".into(), "mine".into())
    );
    assert_eq!(read(&path("b")), "mine");

    // The rest can follow once its name is free, and redo covers it alone.
    fs::remove_file(path("a")).unwrap();
    let rest = renames
        .undo(&partial.remaining.unwrap(), &partial.revision)
        .unwrap();
    assert!(rest.is_complete());
    assert_eq!(read(&path("a")), "mine");
    let redone = renames
        .undo(&rest.inverse.unwrap(), &rest.revision)
        .unwrap();
    assert!(path("a2").exists() && path("b").exists());

    // An edited file stays where it is.
    fs::write(path("a2"), "edited later").unwrap();
    let refused = renames
        .undo(&redone.inverse.unwrap(), &redone.revision)
        .unwrap_err();
    assert_eq!(refused.failures, [ItemFailure::new("a2", Error::Stale)]);
    assert_eq!(read(&path("a2")), "edited later");
    assert!(!path("a").exists());
}
