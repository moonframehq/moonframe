//! In-process editor streams. Only the trusted native replica can submit
//! deltas. No document id, peer id or Loro bytes come from a guest message.

use {
    crate::{
        DocId, Document, Limits,
        syncer::{Command, Syncer},
    },
    futures::task::AtomicWaker,
    std::{
        collections::BTreeMap,
        sync::{
            Arc, OnceLock, Weak,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, Receiver, Sender, SyncSender},
        },
    },
};

const MAX_EDITORS: usize = 16;
const QUEUE: usize = 32;
/// The largest change one guest edit may send.
const EDIT_BYTES: usize = 64 << 10;
/// Past this size a document takes no more guest edits. Below what
/// [`Editors::join`] sends, so guests can't leave it too large to share.
const DOC_BYTES: usize = 2 << 20;
const CLOSED: &str = "this editing session has ended";

/// Owner's permission for one editor on one document. Drop it to revoke,
/// including work already waiting on the sync thread.
pub struct Grant(Arc<Lease>);

impl Grant {
    /// Give this grant a deadline once. The sync thread checks the same
    /// deadline before merging, even when the transport task is delayed.
    pub fn expire_at(&self, deadline: std::time::Instant) {
        let _ = self.0.deadline.set(deadline);
    }
}

struct Lease {
    deadline: OnceLock<std::time::Instant>,
    active: AtomicBool,
    tx: SyncSender<Frame>,
    wake: AtomicWaker,
}

impl Lease {
    fn close(&self) {
        self.active.store(false, Ordering::Release);
        // Wake an idle editor. A full queue already wakes it.
        self.send(Frame::Closed);
    }

    fn send(&self, frame: Frame) -> bool {
        let sent = self.tx.try_send(frame).is_ok();
        self.wake.wake();
        sent
    }
}

impl Drop for Grant {
    fn drop(&mut self) {
        self.0.close();
    }
}

pub(crate) enum Frame {
    // keep-sorted start
    Accepted,
    Closed,
    Snapshot(Vec<u8>),
    Update(Arc<[u8]>),
    // keep-sorted end
}

pub(super) struct Subscriber {
    pub(super) doc: DocId,
    lease: Weak<Lease>,
}

impl Drop for Subscriber {
    fn drop(&mut self) {
        if let Some(lease) = self.lease.upgrade() {
            lease.close();
        }
    }
}

fn active(weak: &Weak<Lease>) -> Option<Arc<Lease>> {
    weak.upgrade().filter(|lease| {
        lease.active.load(Ordering::Acquire)
            && lease
                .deadline
                .get()
                .is_none_or(|until| std::time::Instant::now() < *until)
    })
}

pub(crate) struct Port {
    doc: DocId,
    lease: Weak<Lease>,
    commands: Sender<Command>,
    pub(crate) incoming: Receiver<Frame>,
    pending: usize,
}

impl Drop for Port {
    fn drop(&mut self) {
        self.close();
    }
}

/// Keep this on the trusted owner's side. Bound to one provider lifetime.
#[derive(Clone, Default)]
pub struct Invitations(Arc<OnceLock<Sender<Command>>>);

impl Invitations {
    pub(crate) fn start(&self, syncer: &Syncer) {
        let _ = self.0.set(syncer.commands.clone());
    }

    pub(crate) fn connect(&self, doc: DocId) -> Result<(Grant, Port), String> {
        let commands = self.0.get().ok_or("not started")?;
        let (tx, incoming) = mpsc::sync_channel(QUEUE);
        let grant = Grant(Arc::new(Lease {
            deadline: OnceLock::new(),
            active: AtomicBool::new(true),
            wake: AtomicWaker::new(),
            tx,
        }));
        let lease = Arc::downgrade(&grant.0);
        commands
            .send(Command::Join(Subscriber {
                doc: doc.clone(),
                lease: lease.clone(),
            }))
            .map_err(|error| error.to_string())?;
        Ok((grant, Port {
            doc,
            lease,
            commands: commands.clone(),
            incoming,
            pending: 0,
        }))
    }
}

impl Port {
    pub(crate) fn close(&self) {
        if let Some(lease) = active(&self.lease) {
            lease.close();
        }
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        active(&self.lease)
            .map(drop)
            .ok_or_else(|| CLOSED.to_owned())
    }

    // Register before reading so a frame or revocation cannot be lost
    // between an empty receive and parking the relay task.
    pub(crate) async fn next(&mut self) -> Result<Frame, String> {
        use std::{sync::mpsc::TryRecvError, task::Poll};
        std::future::poll_fn(move |cx| {
            let Some(lease) = active(&self.lease) else {
                return Poll::Ready(Err(CLOSED.to_owned()));
            };
            lease.wake.register(cx.waker());
            match self.incoming.try_recv() {
                Ok(frame) => Poll::Ready(Ok(frame)),
                Err(TryRecvError::Disconnected) => Poll::Ready(Err(CLOSED.to_owned())),
                Err(TryRecvError::Empty) => Poll::Pending,
            }
        })
        .await
    }

    pub(crate) fn ready(&self) -> Result<(), String> {
        self.check()?;
        if self.pending >= QUEUE / 2 {
            return Err("wait for the owner's copy to catch up".to_owned());
        }
        Ok(())
    }

    pub(crate) fn submit(&mut self, bytes: Vec<u8>, weight: usize) -> Result<(), String> {
        self.check()?;
        if bytes.len().max(weight) > EDIT_BYTES {
            return Err("edit too large".to_owned());
        }
        self.commands
            .send(Command::Submit(Submission {
                doc: self.doc.clone(),
                lease: self.lease.clone(),
                bytes,
                weight,
            }))
            .map_err(|_| CLOSED.to_owned())?;
        self.pending += 1;
        Ok(())
    }

    pub(crate) fn accepted(&mut self) {
        self.pending = self.pending.saturating_sub(1);
    }
}

pub(super) struct Submission {
    pub(super) doc: DocId,
    lease: Weak<Lease>,
    bytes: Vec<u8>,
    /// What the edit may add once saved, beyond its bytes.
    weight: usize,
}

#[derive(Default)]
pub(super) struct Editors {
    subscribers: Vec<Subscriber>,
    /// The most each joined document may be: its last snapshot plus what every
    /// change since may have added, so a guest edit doesn't export it to find
    /// out.
    sizes: BTreeMap<DocId, usize>,
}

impl Editors {
    // The snapshot and subscription are one command. Every owner edit
    // either precedes the snapshot or follows it in the same FIFO.
    pub(super) fn join(&mut self, sub: Subscriber, document: Option<&Document>) {
        self.subscribers.retain(|s| active(&s.lease).is_some());
        let (Some(lease), Some(document)) = (active(&sub.lease), document) else {
            return;
        };
        if self.subscribers.len() >= MAX_EDITORS {
            return;
        }
        let Ok(snapshot) = document.snapshot() else {
            return;
        };
        let size = snapshot.len();
        if size <= Limits::default().update_bytes && lease.send(Frame::Snapshot(snapshot)) {
            self.sizes.insert(sub.doc.clone(), size);
            self.subscribers.push(sub);
        }
    }

    pub(super) fn end(&mut self, id: &DocId) {
        self.subscribers.retain(|s| &s.doc != id);
        self.sizes.remove(id);
    }

    pub(super) fn submit(&mut self, submission: Submission, doc: Option<&Document>) -> bool {
        let Some(lease) = active(&submission.lease) else {
            return false;
        };
        let Some(doc) = doc.filter(|doc| self.fits(&submission, doc)) else {
            lease.close();
            return false;
        };
        let Ok(changed) = doc.apply(&submission.bytes) else {
            lease.close();
            return false;
        };
        if changed {
            self.broadcast(&submission.doc, &submission.bytes, Some(&submission));
        }
        if !lease.send(Frame::Accepted) {
            lease.close();
        }
        changed
    }

    /// Whether the document has room for a guest's change.
    fn fits(&mut self, submission: &Submission, doc: &Document) -> bool {
        let more = submission.bytes.len().saturating_add(submission.weight);
        let fits = |size: usize| size.saturating_add(more) <= DOC_BYTES;
        if let Some(size) = self.sizes.get_mut(&submission.doc)
            && fits(*size)
        {
            *size += more;
            return true;
        }
        // The estimate only grows, so measure again before refusing.
        let Ok(snapshot) = doc.snapshot() else {
            return false;
        };
        let fits = fits(snapshot.len());
        let size = snapshot.len()
            + if fits {
                more
            } else {
                0
            };
        self.sizes.insert(submission.doc.clone(), size);
        fits
    }

    pub(super) fn broadcast(&mut self, id: &DocId, bytes: &[u8], source: Option<&Submission>) {
        // A guest's change was already charged, with its weight, in `fits`.
        if source.is_none()
            && let Some(size) = self.sizes.get_mut(id)
        {
            *size = size.saturating_add(bytes.len());
        }
        let mut update = None;
        self.subscribers.retain(|s| {
            if &s.doc != id {
                return true;
            }
            let Some(lease) = active(&s.lease) else {
                return false;
            };
            if source.is_some_and(|sender| sender.lease.ptr_eq(&s.lease)) {
                return true;
            }
            // Losing even one delta would strand later edits. Disconnect
            // slow readers instead of blocking the owner's sync thread.
            bytes.len() <= Limits::default().update_bytes
                && lease.send(Frame::Update(Arc::clone(
                    update.get_or_insert_with(|| Arc::from(bytes)),
                )))
        });
    }
}
