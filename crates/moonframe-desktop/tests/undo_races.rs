//! Owner callbacks that stall or call back into the history. Channels fix the
//! order, so nothing here depends on timing. A watchdog turns a deadlock into
//! a failure.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use {
    moonframe_desktop::{
        Applied, Change, Error, HistoryKind, InstanceId, Inverse, InverseEffect, ItemFailure,
        OperationId, Revision, Snapshot, UndoDirection, UndoHistory, UndoReceipt, UndoTarget,
    },
    std::{
        sync::{
            Arc, Mutex, Weak,
            atomic::{AtomicU64, AtomicUsize, Ordering},
            mpsc::{self, Receiver, Sender},
        },
        thread,
        time::Duration,
    },
};

const WATCHDOG: Duration = Duration::from_secs(10);

type Gate = (Sender<()>, Receiver<()>);

/// A counter whose next read can be held after it has seen the value.
#[derive(Default)]
struct Target {
    revision: AtomicU64,
    gate: Mutex<Option<Gate>>,
}

fn revision(n: u64) -> Revision {
    Revision::new(n.to_string()).unwrap()
}

impl UndoTarget for Target {
    fn revision(&self) -> Result<Revision, Error> {
        let seen = revision(self.revision.load(Ordering::SeqCst));
        let gate = self.gate.lock().unwrap().take();
        if let Some((entered, go)) = gate {
            entered.send(()).unwrap();
            go.recv().unwrap();
        }
        Ok(seen)
    }
}

impl Target {
    /// Hold the next read. Wait on the first half, then release the second.
    fn hold(&self) -> (Receiver<()>, Sender<()>) {
        let (entered, waiting) = mpsc::channel();
        let (release, go) = mpsc::channel();
        *self.gate.lock().unwrap() = Some((entered, go));
        (waiting, release)
    }
}

/// Steps the counter. Its effect and destructor call back into the history.
struct Step {
    target: Arc<Target>,
    history: Weak<UndoHistory>,
    dropped: Arc<AtomicUsize>,
    effect: InverseEffect,
    redo: Option<InverseEffect>,
}

impl Step {
    fn touch(&self) {
        if let Some(history) = self.history.upgrade() {
            history.latest(UndoDirection::Undo);
        }
    }
}

impl Drop for Step {
    fn drop(&mut self) {
        self.touch();
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

impl Inverse for Step {
    fn effect(&self) -> InverseEffect {
        self.touch();
        self.effect
    }

    fn check(&self, _: &Revision) -> Vec<ItemFailure> {
        self.touch();
        Vec::new()
    }

    fn apply(&mut self, expected: &Revision) -> Result<Applied, Error> {
        self.touch();
        if self.target.revision()? != *expected {
            return Err(Error::Stale);
        }
        let next = self.target.revision.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(Applied {
            revision: revision(next),
            failures: Vec::new(),
            redo: self.redo.map(|effect| {
                Box::new(Self {
                    target: self.target.clone(),
                    history: self.history.clone(),
                    dropped: self.dropped.clone(),
                    effect,
                    redo: self.redo,
                }) as Box<dyn Inverse>
            }),
            remaining: None,
        })
    }
}

#[derive(Clone)]
struct Fixture {
    target: Arc<Target>,
    history: Arc<UndoHistory>,
    dropped: Arc<AtomicUsize>,
}

impl Fixture {
    fn new() -> Self {
        let target = Arc::new(Target::default());
        Self {
            history: Arc::new(UndoHistory::new(
                InstanceId::new("notes").unwrap(),
                HistoryKind::Document,
                target.clone(),
            )),
            target,
            dropped: Arc::default(),
        }
    }

    /// Make a change without recording it yet.
    fn change(&self, effect: InverseEffect, redo: Option<InverseEffect>) -> Change {
        let before = self.target.revision.fetch_add(1, Ordering::SeqCst);
        Change {
            label: "Edit".into(),
            before: revision(before),
            after: revision(before + 1),
            inverse: Box::new(Step {
                target: self.target.clone(),
                history: Arc::downgrade(&self.history),
                dropped: self.dropped.clone(),
                effect,
                redo,
            }),
        }
    }

    fn record(&self, change: Change) -> Result<UndoReceipt, Error> {
        self.history
            .record(&Snapshot::completed(OperationId::random()), change)
    }

    fn edit(&self) -> UndoReceipt {
        let safe = InverseEffect::Memory;
        self.record(self.change(safe, Some(safe))).unwrap()
    }

    fn undo(&self, receipt: &UndoReceipt) -> Option<UndoReceipt> {
        let now = self.history.check(receipt).unwrap().revision;
        self.history.undo(receipt, &now).unwrap().inverse
    }

    fn dropped(&self) -> usize {
        self.dropped.load(Ordering::SeqCst)
    }

    /// Record a new change whose revision read stalls while `meanwhile` runs.
    fn delayed(&self, meanwhile: impl FnOnce()) -> Result<UndoReceipt, Error> {
        self.delay(self.change(InverseEffect::Memory, None), meanwhile)
    }

    fn delay(&self, change: Change, meanwhile: impl FnOnce()) -> Result<UndoReceipt, Error> {
        let (entered, release) = self.target.hold();
        let late = {
            let fixture = self.clone();
            thread::spawn(move || fixture.record(change))
        };
        entered.recv().unwrap();
        meanwhile();
        release.send(()).unwrap();
        late.join().unwrap()
    }
}

fn watched(test: impl FnOnce() + Send + 'static) {
    let (done, finished) = mpsc::channel();
    let worker = thread::spawn(move || {
        test();
        let _ = done.send(());
    });
    if finished.recv_timeout(WATCHDOG) == Err(mpsc::RecvTimeoutError::Timeout) {
        panic!("a callback ran under the history lock");
    }
    worker.join().unwrap();
}

#[test]
fn a_delayed_record_cannot_wipe_a_newer_change() {
    watched(|| {
        let fixture = Fixture::new();
        let mut newer = None;
        let late = fixture.delayed(|| newer = Some(fixture.edit()));
        assert_eq!(late, Err(Error::Stale));
        let newer = newer.unwrap();
        assert_eq!(
            fixture.history.latest(UndoDirection::Undo).as_ref(),
            Some(&newer)
        );
        assert!(fixture.history.check(&newer).unwrap().is_ready());
        // Only the late change's own inverse has gone.
        assert_eq!(fixture.dropped(), 1);
    });
}

#[test]
fn a_delayed_record_cannot_cross_a_boundary() {
    watched(|| {
        let fixture = Fixture::new();
        // The revision is unchanged, so only the epoch can tell.
        let late = fixture.delayed(|| fixture.history.boundary());
        assert_eq!(late, Err(Error::Stale));
        assert!(fixture.history.latest(UndoDirection::Undo).is_none());
        fixture.edit();
    });
}

#[test]
fn a_delayed_record_cannot_wipe_the_redo_of_a_finished_undo() {
    watched(|| {
        let fixture = Fixture::new();
        let receipt = fixture.edit();
        // A content revision can name an earlier state again, so this late
        // change ends where the recorded one did.
        let mut change = fixture.change(InverseEffect::Memory, None);
        fixture.target.revision.store(1, Ordering::SeqCst);
        change.before = revision(9);
        change.after = revision(1);
        let mut redo = None;
        let late = fixture.delay(change, || redo = fixture.undo(&receipt));
        assert_eq!(late, Err(Error::Stale));
        assert!(fixture.history.check(&redo.unwrap()).unwrap().is_ready());
    });
}

#[test]
fn looking_at_a_receipt_does_not_refuse_a_delayed_record() {
    watched(|| {
        let fixture = Fixture::new();
        let older = fixture.edit();
        // The check is stale by now, and it changes nothing.
        let late = fixture.delayed(|| {
            assert_eq!(fixture.history.check(&older), Err(Error::Stale));
        });
        assert!(fixture.history.check(&late.unwrap()).unwrap().is_ready());
    });
}

#[test]
fn inverses_may_use_the_history_as_they_are_asked_and_dropped() {
    watched(|| {
        let fixture = Fixture::new();
        let safe = InverseEffect::Memory;

        // Refused as unsafe, then a redo that turns out unsafe.
        let unsafe_change = fixture.change(InverseEffect::Overwrite, None);
        assert_eq!(fixture.record(unsafe_change), Err(Error::Unsupported));
        assert_eq!(fixture.dropped(), 1);
        let receipt = fixture
            .record(fixture.change(safe, Some(InverseEffect::Delete)))
            .unwrap();
        assert!(fixture.undo(&receipt).is_none());
        assert_eq!(fixture.dropped(), 3);

        // New work drops the redo side.
        let receipt = fixture.edit();
        fixture.undo(&receipt).unwrap();
        fixture.edit();
        assert_eq!(fixture.dropped(), 5);

        // An unrecorded change drops the undo side.
        drop(fixture.change(safe, None));
        fixture.edit();
        assert_eq!(fixture.dropped(), 7);

        // A full history drops its oldest, and a boundary drops the rest.
        let oldest = fixture.history.latest(UndoDirection::Undo).unwrap();
        let mut recorded = 1;
        while fixture.history.check(&oldest) != Err(Error::Unavailable) {
            fixture.edit();
            recorded += 1;
        }
        assert_eq!(fixture.dropped(), 8);
        fixture.history.boundary();
        assert_eq!(fixture.dropped(), 7 + recorded);
    });
}

#[test]
fn a_boundary_during_an_undo_retires_both_inverses_outside_the_lock() {
    watched(|| {
        for refused in [false, true] {
            let fixture = Fixture::new();
            let receipt = fixture.edit();
            let (entered, release) = fixture.target.hold();
            let worker = {
                let fixture = fixture.clone();
                let expected = revision(u64::from(!refused));
                thread::spawn(move || fixture.history.undo(&receipt, &expected))
            };
            entered.recv().unwrap();
            fixture.history.boundary();
            release.send(()).unwrap();
            match worker.join().unwrap() {
                Ok(undone) => assert!(!refused && undone.inverse.is_none()),
                Err(error) => assert!(refused && error.code == Error::Stale),
            }
            assert_eq!(
                fixture.dropped(),
                if refused {
                    1
                } else {
                    2
                }
            );
            for side in [UndoDirection::Undo, UndoDirection::Redo] {
                assert!(fixture.history.latest(side).is_none());
            }
        }
    });
}
