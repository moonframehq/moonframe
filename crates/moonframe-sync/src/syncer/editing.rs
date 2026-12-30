//! In-process editor streams. Only the trusted native replica can submit
//! deltas. No document id, peer id or Loro bytes come from a guest message.

use {
    crate::{
        DocId, Document, Error, Limits,
        provider::{json_size, replaced_json_size},
        syncer::{Command, Syncer},
    },
    futures::task::AtomicWaker,
    loro::ContainerID,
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
/// The most one guest edit may write, weighed before it changes the copy.
pub(crate) const EDIT_BYTES: usize = 64 << 10;
/// The largest delta it may send: what it writes, and the encoding around it.
const DELTA_BYTES: usize = 2 * EDIT_BYTES;
/// Past this size a document takes no more guest edits. Below what
/// [`Editors::join`] sends, so guests can't leave it too large to share.
const DOC_BYTES: usize = 2 << 20;
/// Past this projected JSON size a document takes no more guest edits, leaving
/// room for the relay `View` envelope inside a 2 MiB frame.
pub const MAX_VIEW_BYTES: usize = DOC_BYTES - 128;
const CLOSED: &str = "this editing session has ended";
const FULL: &str = "the document is full: it takes no more guest edits";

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
    /// Why it ended: the document had no room for this editor's change.
    full: AtomicBool,
    tx: SyncSender<Frame>,
    wake: AtomicWaker,
}

impl Lease {
    fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
            && self
                .deadline
                .get()
                .is_none_or(|until| std::time::Instant::now() < *until)
    }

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

    fn close_full(&self) {
        self.full.store(true, Ordering::Release);
        self.close();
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
    weak.upgrade().filter(|lease| lease.is_active())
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
            full: AtomicBool::new(false),
            tx,
            wake: AtomicWaker::new(),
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

    fn live(&self) -> Result<Arc<Lease>, String> {
        let Some(lease) = self.lease.upgrade() else {
            return Err(CLOSED.to_owned());
        };
        if lease.is_active() {
            return Ok(lease);
        }
        let full = lease.full.load(Ordering::Acquire);
        Err(if full {
            FULL
        } else {
            CLOSED
        }
        .to_owned())
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        self.live().map(drop)
    }

    // Register before reading so a frame or revocation cannot be lost
    // between an empty receive and parking the relay task.
    pub(crate) async fn next(&mut self) -> Result<Frame, String> {
        use std::{sync::mpsc::TryRecvError, task::Poll};
        std::future::poll_fn(move |cx| {
            let lease = match self.live() {
                Ok(lease) => lease,
                Err(error) => return Poll::Ready(Err(error)),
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

    pub(crate) fn submit(
        &mut self,
        bytes: Vec<u8>,
        weight: usize,
        json_growth: usize,
        replaced: Option<(ContainerID, String)>,
    ) -> Result<(), String> {
        self.check()?;
        if bytes.len() > DELTA_BYTES || weight > EDIT_BYTES {
            return Err("edit too large".to_owned());
        }
        self.commands
            .send(Command::Submit(Submission {
                doc: self.doc.clone(),
                lease: self.lease.clone(),
                bytes,
                weight,
                json_growth,
                replaced,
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
    /// Upper bound on JSON bytes this edit may add to the projected view.
    json_growth: usize,
    /// Live map container and key replaced by a non-nil `Set`, if any.
    replaced: Option<(ContainerID, String)>,
}

#[derive(Clone, Copy)]
struct Size {
    snapshot: usize,
    json: usize,
}

#[derive(Default)]
pub(super) struct Editors {
    subscribers: Vec<Subscriber>,
    /// Upper bounds on each joined document's saved snapshot and projected JSON
    /// view, so normal guest edits don't export or walk the document.
    /// Missing after an owner's edit.
    sizes: BTreeMap<DocId, Size>,
}

impl Editors {
    // The snapshot and subscription are one command. Every owner edit
    // either precedes the snapshot or follows it in the same FIFO.
    pub(super) fn join(&mut self, sub: Subscriber, document: Option<&Document>) {
        self.subscribers.retain(|s| active(&s.lease).is_some());
        let (Some(lease), Some(document)) = (active(&sub.lease), document) else {
            return;
        };
        // An owner's refused edit leaves an empty document in memory, which
        // doesn't make it one to invite to.
        if self.subscribers.len() >= MAX_EDITORS || document.len_ops() == 0 {
            return;
        }
        let Ok(snapshot) = document.snapshot() else {
            return;
        };
        let size = snapshot.len();
        if size > Limits::default().update_bytes {
            return;
        }
        let json = json_size(document.loro());
        if json <= MAX_VIEW_BYTES && lease.send(Frame::Snapshot(snapshot)) {
            self.sizes.insert(sub.doc.clone(), Size {
                snapshot: size,
                json,
            });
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
        let Some(doc) = doc else {
            lease.close();
            return false;
        };
        if !self.fits(&submission, doc) {
            lease.close_full();
            return false;
        }
        let changed = match doc.apply(&submission.bytes) {
            Ok(changed) => changed,
            Err(Error::TooManyOps { .. }) => {
                lease.close_full();
                return false;
            },
            Err(_) => {
                lease.close();
                return false;
            },
        };
        if changed {
            self.broadcast(&submission.doc, &submission.bytes, Some(&submission));
        }
        if !lease.send(Frame::Accepted) {
            lease.close();
        }
        changed
    }

    /// Whether the document has room for a guest's change in both its saved
    /// snapshot and its projected JSON view.
    fn fits(&mut self, submission: &Submission, doc: &Document) -> bool {
        let more_snapshot = submission.bytes.len().saturating_add(submission.weight);
        let more_json = submission.json_growth;
        let mut replaced = None;
        let mut replaced_bytes = || {
            *replaced.get_or_insert_with(|| {
                submission
                    .replaced
                    .as_ref()
                    .map_or(0, |target| replaced_json_size(doc.loro(), target))
            })
        };
        if let Some(size) = self.sizes.get_mut(&submission.doc)
            && size.snapshot.saturating_add(more_snapshot) <= DOC_BYTES
        {
            if size.json.saturating_add(more_json) <= MAX_VIEW_BYTES {
                size.snapshot += more_snapshot;
                size.json += more_json;
                return true;
            }
            if size.json <= MAX_VIEW_BYTES {
                let net = size
                    .json
                    .saturating_sub(replaced_bytes())
                    .saturating_add(more_json);
                if net <= MAX_VIEW_BYTES {
                    size.snapshot += more_snapshot;
                    // Keep a true upper bound even if a concurrent LWW edit retains the old value.
                    size.json = size.json.max(net);
                    return true;
                }
            }
        }
        // Each estimate only grows, so re-measure only whichever bound was
        // missing or crossed, without copying or mutating the document.
        let cached = self.sizes.get(&submission.doc).copied();
        let snapshot = match cached
            .map(|size| size.snapshot)
            .filter(|size| size.saturating_add(more_snapshot) <= DOC_BYTES)
        {
            Some(size) => size,
            None => match doc.snapshot() {
                Ok(bytes) => bytes.len(),
                Err(_) => return false,
            },
        };
        let replaced_len = replaced_bytes();
        let json = match cached.map(|size| size.json).filter(|&size| {
            size <= MAX_VIEW_BYTES
                && size.saturating_sub(replaced_len).saturating_add(more_json) <= MAX_VIEW_BYTES
        }) {
            Some(size) => size,
            None => json_size(doc.loro()),
        };
        let net_json = json.saturating_sub(replaced_len).saturating_add(more_json);
        let ok = snapshot.saturating_add(more_snapshot) <= DOC_BYTES
            && json <= MAX_VIEW_BYTES
            && net_json <= MAX_VIEW_BYTES;
        let next = if ok {
            Size {
                snapshot: snapshot + more_snapshot,
                json: json.max(net_json),
            }
        } else {
            Size { snapshot, json }
        };
        self.sizes.insert(submission.doc.clone(), next);
        ok
    }

    pub(super) fn broadcast(&mut self, id: &DocId, bytes: &[u8], source: Option<&Submission>) {
        // An owner's change may add far more than its bytes (see `weight`),
        // and nothing says how much: measure at the next guest edit. A guest's
        // was already charged in `fits`.
        if source.is_none() {
            self.sizes.remove(id);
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
