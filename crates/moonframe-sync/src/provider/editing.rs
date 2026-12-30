//! One native guest's copy of a mod document. This API is for a trusted
//! host. Never hand the replica, its history or a raw import API to a mod.
//! An editor accepts the same four data operations as the local provider.

use {
    crate::{
        Document, Limits,
        provider::{Edit, doc_id, field, path},
        syncer::{
            editing::{EDIT_BYTES, Frame, Port},
            fresh_peer,
        },
    },
    moonframe_core::Data,
    std::{
        sync::mpsc::RecvTimeoutError,
        time::{Duration, Instant},
    },
};

pub use crate::syncer::editing::{Grant, Invitations, MAX_VIEW_BYTES};

impl Invitations {
    /// Authorize one native editor. The caller chooses the exact owner and
    /// document. Never derive them from the guest's request. Keep the grant
    /// on the owner's side and drop it to end this editor's access.
    ///
    /// Returns immediately. Wait for [`Change::Opened`] on a background thread.
    /// Missing, deleted and oversized documents fail closed on that first read.
    pub fn invite(&self, owner: &str, name: &str) -> Result<(Grant, Editor), String> {
        let (grant, port) = self.connect(doc_id(owner, name)?)?;
        Ok((grant, Editor {
            name: name.to_owned(),
            port,
            replica: None,
            since: Instant::now(),
            edits: 0,
        }))
    }
}

/// What arrived from the owner. An acknowledgement means merged, not flushed to disk.
#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    // keep-sorted start
    Accepted,
    Opened,
    Updated,
    // keep-sorted end
}

/// A private, in-memory replica. Read and edit it on a guest worker, never
/// the drawing thread. A disconnected replica cannot be reused on a new grant.
pub struct Editor {
    name: String,
    port: Port,
    replica: Option<Document>,
    since: Instant,
    edits: usize,
}

impl Editor {
    /// Apply one incoming change, returning None on timeout. On disconnect
    /// the caller must discard any optimistic state and obtain a fresh grant.
    pub fn receive(&mut self, timeout: Duration) -> Result<Option<Change>, String> {
        self.port.check()?;
        let frame = match self.port.incoming.recv_timeout(timeout) {
            Ok(frame) => frame,
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => return Err("owner disconnected".to_owned()),
        };
        self.accept(frame).map(Some)
    }

    /// Wait without blocking the relay runtime. Safe to cancel while idle.
    pub async fn next_change(&mut self) -> Result<Change, String> {
        let frame = self.port.next().await?;
        self.accept(frame)
    }

    fn accept(&mut self, frame: Frame) -> Result<Change, String> {
        self.port.check()?;
        let change = match frame {
            Frame::Snapshot(bytes) => {
                let document =
                    Document::new(fresh_peer(), Limits::default()).map_err(|e| e.to_string())?;
                self.merge(&document, &bytes)?;
                self.replica = Some(document);
                Change::Opened
            },
            Frame::Update(bytes) => {
                self.merge(self.document()?, &bytes)?;
                Change::Updated
            },
            Frame::Accepted => {
                self.port.accepted();
                Change::Accepted
            },
            Frame::Closed => return Err("editing ended".to_owned()),
        };
        Ok(change)
    }

    fn merge(&self, document: &Document, bytes: &[u8]) -> Result<(), String> {
        document.apply(bytes).map(drop).map_err(|error| {
            self.port.close();
            error.to_string()
        })
    }

    fn document(&self) -> Result<&Document, String> {
        self.port.check()?;
        self.replica
            .as_ref()
            .ok_or_else(|| "waiting for the first snapshot".to_owned())
    }

    /// Only the granted document's current fields, including stable row ids.
    pub fn value(&self) -> Result<Data, String> {
        Ok(path::value(self.document()?.loro()))
    }

    /// Whether `id` names a live, non-root table currently visible in [`Self::value`].
    pub fn has_table(&self, id: &str) -> Result<bool, String> {
        Ok(path::has_table(self.document()?.loro(), id))
    }

    /// Whether applying `message` keeps this replica's projected JSON view
    /// within [`MAX_VIEW_BYTES`], using the same bound the sync thread checks.
    pub fn fits_view(&self, message: &Data) -> Result<bool, String> {
        let edit = Edit::read(message)?;
        if edit.doc != self.name {
            return Err("the edit names a different document".to_owned());
        }
        let doc = self.document()?.loro();
        let current = path::json_size(doc);
        let replaced = edit
            .replaced(doc)
            .map_or(0, |target| path::replaced_json_size(doc, &target));
        Ok(current <= MAX_VIEW_BYTES
            && current
                .saturating_sub(replaced)
                .saturating_add(edit.json_growth())
                <= MAX_VIEW_BYTES)
    }

    /// Apply locally before the round trip. True means a delta was sent and
    /// will receive one [`Change::Accepted`]. False means nothing changed.
    pub fn edit(&mut self, message: &Data) -> Result<bool, String> {
        self.port.ready()?;
        if self.since.elapsed() >= Duration::from_secs(1) {
            self.since = Instant::now();
            self.edits = 0;
        }
        if self.edits >= 64 {
            return Err("too many edits in one second".to_owned());
        }
        self.edits += 1;
        if field(message, "forget").is_some() {
            return Err("an editor cannot remove a mod's documents".to_owned());
        }
        let edit = Edit::read(message)?;
        if edit.doc != self.name {
            return Err("the edit names a different document".to_owned());
        }
        // Refused before the local copy changes, so the session goes on.
        if edit.weight() > EDIT_BYTES {
            return Err("edit too large".to_owned());
        }
        let doc = self.document()?;
        let replaced = edit.replaced(doc.loro());
        let before = doc.version();
        edit.apply(doc)?;
        doc.commit();
        if before == doc.version() {
            return Ok(false);
        }
        let result = doc
            .updates_since(&before)
            .map_err(|e| e.to_string())
            .and_then(|bytes| {
                self.port
                    .submit(bytes, edit.weight(), edit.json_growth(), replaced)
            });
        if let Err(error) = result {
            // A later edit may depend on this change. Never let it follow a
            // delta the owner missed.
            self.port.close();
            return Err(error);
        }
        Ok(true)
    }
}
