//! Document lifecycle for one owner: draft, save, conflict and recovery.
//!
//! Two counters stay apart. [`Revision`] names what the store holds and moves
//! on a save or an external write. [`EditRevision`] names the draft in memory
//! and moves on every content change, so typing during a save is never lost
//! and an inverse can be checked against exactly the draft it undoes.
//!
//! Every method may read or write the store. Call them on a worker.
use {
    crate::{Error, HostId, Kind, ObjectId, ObjectRef, ProviderId, Revision, lock},
    serde::{Deserialize, Serialize},
    std::{
        collections::BTreeSet,
        sync::{Arc, Mutex, MutexGuard},
    },
};

// keep-sorted start
mod files;
mod history;
// keep-sorted end

pub use history::{DocumentChange, DocumentHistory};

pub use files::{FileDocuments, FileDrafts};

/// Counts content changes of one open document, from 1.
pub type EditRevision = u64;

/// The largest document and draft this contract holds in memory.
pub const MAX_DOCUMENT_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentState {
    // keep-sorted start
    Clean,
    Conflict,
    Dirty,
    Saving,
    // keep-sorted end
}

/// State without content, safe to publish to the document's own views.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentSnapshot {
    pub document: ObjectId,
    pub state: DocumentState,
    #[serde(with = "crate::decimal")]
    pub edit: EditRevision,
    /// The stored revision the draft is based on, `None` before a first save.
    pub saved: Option<Revision>,
    /// What the store holds instead, in a conflict. `None` there means the
    /// stored document is gone.
    pub external: Option<Revision>,
}

/// What a person chose for a conflict. Both name the external revision they
/// looked at, so a further external write is a new conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictChoice {
    // keep-sorted start
    /// Keep the draft, based on `external` from now on. The next save writes
    /// it. `None` recreates a document that is gone.
    KeepMine { external: Option<Revision> },
    /// Drop the draft and read the stored content.
    TakeTheirs { external: Revision },
    // keep-sorted end
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub revision: Revision,
    pub content: Arc<Vec<u8>>,
}

/// Where an owner keeps documents. Implementations resolve the opaque ID
/// themselves and never put a path, name or content in an error.
pub trait DocumentStore: Send + Sync {
    /// The current content, or `None` when the document does not exist.
    fn read(&self, id: &ObjectId) -> Result<Option<Stored>, Error>;
    /// Replace the content in one step only while the store still holds the
    /// content of `expected`, or create it only while there is nothing for
    /// `None`. Anything else returns [`Error::Conflict`] and changes nothing.
    /// Compare the content itself: a revision made of a time and a size can
    /// stay the same across a change.
    fn replace(
        &self,
        id: &ObjectId,
        expected: Option<&Stored>,
        content: &[u8],
    ) -> Result<Revision, Error>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// What the store held when the edits began, to notice any change to it
    /// after a restart.
    pub base: Option<Stored>,
    pub content: Vec<u8>,
}

/// Private storage for unsaved drafts. Separate from sessions: a checkpoint
/// never holds or names a draft.
pub trait DraftStore: Send + Sync {
    fn load(&self, id: &ObjectId) -> Result<Option<Draft>, Error>;
    fn keep(&self, id: &ObjectId, draft: &Draft) -> Result<(), Error>;
    fn remove(&self, id: &ObjectId) -> Result<(), Error>;
}

struct Owner {
    origin: HostId,
    provider: ProviderId,
    kind: Kind,
    store: Arc<dyn DocumentStore>,
    drafts: Option<Arc<dyn DraftStore>>,
    open: Mutex<BTreeSet<ObjectId>>,
}

impl Owner {
    fn claim(self: &Arc<Self>, id: &ObjectId) -> Result<Claim, Error> {
        if !lock(&self.open).insert(id.clone()) {
            return Err(Error::Busy);
        }
        Ok(Claim {
            owner: self.clone(),
            id: id.clone(),
        })
    }

    fn draft(&self, id: &ObjectId) -> Result<Option<Draft>, Error> {
        self.drafts
            .as_ref()
            .map_or(Ok(None), |drafts| drafts.load(id))
    }
}

/// One open document per ID. Dropping it frees the ID and leaves any draft.
struct Claim {
    owner: Arc<Owner>,
    id: ObjectId,
}

impl Drop for Claim {
    fn drop(&mut self) {
        lock(&self.owner.open).remove(&self.id);
    }
}

/// One owner's documents.
#[derive(Clone)]
pub struct Documents(Arc<Owner>);

impl Documents {
    pub fn new(
        origin: HostId,
        provider: ProviderId,
        kind: Kind,
        store: Arc<dyn DocumentStore>,
        drafts: Option<Arc<dyn DraftStore>>,
    ) -> Self {
        Self(Arc::new(Owner {
            origin,
            provider,
            kind,
            store,
            drafts,
            open: Mutex::default(),
        }))
    }

    /// An empty document that has never been saved.
    pub fn create(&self) -> Result<Document, Error> {
        let claim = self.0.claim(&ObjectId::random())?;
        Ok(Document::start(claim, None, Arc::default(), true))
    }

    /// Open the current content. Compare the snapshot's `saved` revision with
    /// `object.revision` to learn whether it changed since the reference.
    ///
    /// Returns `Busy` while it is open, `Stale` when it is gone, and
    /// `Conflict` while an unsaved draft waits: [`Self::recover`] that or
    /// [`Self::discard_draft`] first, so nothing typed is written over.
    pub fn open(&self, object: &ObjectRef) -> Result<Document, Error> {
        if (&object.origin, &object.provider, &object.kind)
            != (&self.0.origin, &self.0.provider, &self.0.kind)
        {
            return Err(Error::Denied);
        }
        let claim = self.0.claim(&object.id)?;
        if self.0.draft(&object.id)?.is_some() {
            return Err(Error::Conflict);
        }
        let stored = self.0.store.read(&object.id)?.ok_or(Error::Stale)?;
        fits(&stored.content)?;
        let content = stored.content.clone();
        Ok(Document::start(claim, Some(stored), content, true))
    }

    /// Reopen an unsaved draft, if there is one. It comes back dirty, or in
    /// conflict when the stored document moved on. Nothing is saved.
    pub fn recover(&self, id: &ObjectId) -> Result<Option<Document>, Error> {
        let claim = self.0.claim(id)?;
        let Some(draft) = self.0.draft(id)? else {
            return Ok(None);
        };
        fits(&draft.content)?;
        let document = Document::start(claim, draft.base, draft.content.into(), false);
        // The draft stays useful while its store is offline or denied.
        // The next refresh or save compares it.
        let _ = document.refresh();
        Ok(Some(document))
    }

    pub fn discard_draft(&self, id: &ObjectId) -> Result<(), Error> {
        let _claim = self.0.claim(id)?;
        match &self.0.drafts {
            Some(drafts) => drafts.remove(id),
            None => Ok(()),
        }
    }
}

struct Inner {
    claim: Claim,
    edit: EditRevision,
    content: Arc<Vec<u8>>,
    /// What the store held at the last open, save or look. Shares its bytes
    /// with `content` until the first edit.
    base: Option<Stored>,
    /// The edit whose content the store holds at `base`.
    saved_edit: Option<EditRevision>,
    /// The store differs from `base`. The inner `None` means it is gone.
    conflict: Option<Option<Stored>>,
    saving: bool,
    closed: bool,
}

impl Inner {
    fn state(&self) -> DocumentState {
        if self.saving {
            DocumentState::Saving
        } else if self.conflict.is_some() {
            DocumentState::Conflict
        } else if self.saved_edit == Some(self.edit) {
            DocumentState::Clean
        } else {
            DocumentState::Dirty
        }
    }

    fn snapshot(&self) -> DocumentSnapshot {
        DocumentSnapshot {
            document: self.claim.id.clone(),
            state: self.state(),
            edit: self.edit,
            saved: revision(self.base.as_ref()),
            external: revision(self.conflict.iter().flatten().next()),
        }
    }

    fn change(&mut self, content: Arc<Vec<u8>>) -> Result<(), Error> {
        self.replace_content(content).map(drop)
    }

    fn replace_content(&mut self, content: Arc<Vec<u8>>) -> Result<Arc<Vec<u8>>, Error> {
        self.edit = self.edit.checked_add(1).ok_or(Error::Unavailable)?;
        Ok(std::mem::replace(&mut self.content, content))
    }

    fn stored(&mut self, stored: Stored, edit: EditRevision) {
        self.base = Some(stored);
        self.saved_edit = Some(edit);
        self.conflict = None;
    }

    fn holds(&self, stored: &Stored) -> bool {
        self.base
            .as_ref()
            .is_some_and(|base| base.content == stored.content)
    }

    /// Compare with what the store holds. A clean document follows it, an
    /// edited one keeps its draft.
    fn observe(&mut self, stored: Option<Stored>) -> Result<(), Error> {
        match stored {
            None if self.base.is_none() => self.conflict = None,
            None => self.conflict = Some(None),
            Some(stored) if stored.content == self.content => self.stored(stored, self.edit),
            // The same content under another revision is no change.
            Some(stored) if self.holds(&stored) => {
                self.base = Some(stored);
                self.conflict = None;
            },
            Some(stored) if self.state() == DocumentState::Clean && self.base.is_some() => {
                fits(&stored.content)?;
                self.change(stored.content.clone())?;
                self.stored(stored, self.edit);
            },
            Some(stored) => self.conflict = Some(Some(stored)),
        }
        Ok(())
    }
}

struct Shared {
    owner: Arc<Owner>,
    inner: Mutex<Inner>,
    /// Orders draft writes. Taken before `inner`, never after.
    drafts: Mutex<()>,
}

/// One open document. A clone is the same document.
#[derive(Clone)]
pub struct Document(Arc<Shared>);

impl Document {
    fn start(claim: Claim, base: Option<Stored>, content: Arc<Vec<u8>>, clean: bool) -> Self {
        Self(Arc::new(Shared {
            owner: claim.owner.clone(),
            inner: Mutex::new(Inner {
                claim,
                edit: 1,
                content,
                base,
                saved_edit: clean.then_some(1),
                conflict: None,
                saving: false,
                closed: false,
            }),
            drafts: Mutex::default(),
        }))
    }

    fn live(&self) -> Result<MutexGuard<'_, Inner>, Error> {
        let inner = lock(&self.0.inner);
        if inner.closed {
            return Err(Error::Stale);
        }
        Ok(inner)
    }

    /// Live and not saving.
    fn idle(&self) -> Result<MutexGuard<'_, Inner>, Error> {
        let inner = self.live()?;
        if inner.saving {
            return Err(Error::Busy);
        }
        Ok(inner)
    }

    pub fn snapshot(&self) -> DocumentSnapshot {
        lock(&self.0.inner).snapshot()
    }

    pub fn content(&self) -> (EditRevision, Arc<Vec<u8>>) {
        let inner = lock(&self.0.inner);
        (inner.edit, inner.content.clone())
    }

    /// A reference for a checkpoint, once there is something stored to name.
    pub fn reference(&self) -> Option<ObjectRef> {
        let inner = lock(&self.0.inner);
        Some(ObjectRef {
            origin: self.0.owner.origin.clone(),
            provider: self.0.owner.provider.clone(),
            kind: self.0.owner.kind.clone(),
            id: inner.claim.id.clone(),
            revision: inner.base.as_ref()?.revision.clone(),
        })
    }

    /// Replace the draft if it is still at `expected`. Allowed while saving
    /// and in conflict. Returns the new edit revision.
    pub fn edit(&self, expected: EditRevision, content: Vec<u8>) -> Result<EditRevision, Error> {
        self.replace_draft(expected, Arc::new(content))
            .map(|(edit, _)| edit)
    }

    // The inverse must capture exactly the draft the edit replaced. Check,
    // swap and return the old allocation under the same document lock.
    fn replace_draft(
        &self,
        expected: EditRevision,
        content: Arc<Vec<u8>>,
    ) -> Result<(EditRevision, Arc<Vec<u8>>), Error> {
        fits(&content)?;
        let mut inner = self.live()?;
        if inner.edit != expected {
            return Err(Error::Conflict);
        }
        let previous = inner.replace_content(content)?;
        Ok((inner.edit, previous))
    }

    /// Write the draft over `expected`, which must be its base and what the
    /// store still holds. Edits made meanwhile stay, and stay dirty.
    /// `Conflict` writes nothing. Read [`Self::snapshot`] for what is there.
    pub fn save(&self, expected: Option<&Revision>) -> Result<DocumentSnapshot, Error> {
        let (id, base, content, saving) = {
            let mut inner = self.idle()?;
            if inner.conflict.is_some() || inner.snapshot().saved.as_ref() != expected {
                return Err(Error::Conflict);
            }
            if inner.state() == DocumentState::Clean && inner.base.is_some() {
                return Ok(inner.snapshot());
            }
            let edit = inner.edit;
            inner.saving = true;
            (
                inner.claim.id.clone(),
                inner.base.clone(),
                inner.content.clone(),
                Saving::new(self, edit),
            )
        };
        let mut written = self.0.owner.store.replace(&id, base.as_ref(), &content);
        let mut external = None;
        if written.is_err() {
            // A write can land and still report a failure, so ask.
            match self.0.owner.store.read(&id) {
                Ok(Some(stored)) if stored.content == content => written = Ok(stored.revision),
                Ok(now) if written == Err(Error::Conflict) => {
                    external = Some(now);
                },
                Ok(_) | Err(_) => {},
            }
        }
        let result = saving.finish(|inner, edit| match written {
            Ok(revision) => {
                inner.stored(Stored { revision, content }, edit);
                Ok(inner.snapshot())
            },
            Err(error) => {
                if external.is_some() {
                    inner.conflict = external;
                }
                Err(error)
            },
        });
        // The save's own outcome is the answer. A draft left behind by a
        // failed cleanup is recognized as saved when it is recovered.
        let _ = self.keep_draft();
        result
    }

    /// Write the draft as a new document and continue with that one. Never
    /// replaces an existing target. Also the way out of a conflict that
    /// keeps both versions.
    pub fn save_as(&self, target: ObjectId) -> Result<DocumentSnapshot, Error> {
        let claim = self.0.owner.claim(&target)?;
        if self.0.owner.draft(&target)?.is_some() {
            return Err(Error::Conflict);
        }
        let (content, saving) = {
            let mut inner = self.idle()?;
            let edit = inner.edit;
            inner.saving = true;
            (inner.content.clone(), Saving::new(self, edit))
        };
        let written = self.0.owner.store.replace(&target, None, &content);
        let (old, snapshot) = saving.finish(|inner, edit| {
            let revision = written?;
            let old = std::mem::replace(&mut inner.claim, claim);
            inner.stored(Stored { revision, content }, edit);
            Ok((old, inner.snapshot()))
        })?;
        // Text typed during the write is in no file yet. The old draft goes
        // only once that text has a draft under the new ID.
        if let Some(drafts) = &self.0.owner.drafts {
            let order = lock(&self.0.drafts);
            if self.draft_in(&order).is_ok() {
                let _ = drafts.remove(&old.id);
            }
        }
        Ok(snapshot)
    }

    /// Look at the store. An unedited document follows an external change. An
    /// edited one, or one whose file is gone, becomes a conflict.
    pub fn refresh(&self) -> Result<DocumentSnapshot, Error> {
        let (id, base) = {
            let inner = self.idle()?;
            (inner.claim.id.clone(), inner.base.clone())
        };
        let stored = self.0.owner.store.read(&id)?;
        let mut inner = self.idle()?;
        if (&inner.claim.id, &inner.base) != (&id, &base) {
            return Err(Error::Busy);
        }
        inner.observe(stored)?;
        Ok(inner.snapshot())
    }

    /// Settle a conflict with a person's choice. Writes nothing to the store.
    pub fn resolve(&self, choice: ConflictChoice) -> Result<DocumentSnapshot, Error> {
        let chosen = match &choice {
            ConflictChoice::KeepMine { external } => external.clone(),
            ConflictChoice::TakeTheirs { external } => Some(external.clone()),
        };
        let (id, seen) = {
            let inner = self.idle()?;
            match &inner.conflict {
                Some(seen) if revision(seen.as_ref()) == chosen => {
                    (inner.claim.id.clone(), seen.clone())
                },
                _ => return Err(Error::Conflict),
            }
        };
        let theirs = matches!(choice, ConflictChoice::TakeTheirs { .. });
        let now = if theirs {
            self.0.owner.store.read(&id)?
        } else {
            seen.clone()
        };
        let snapshot = {
            let mut inner = self.idle()?;
            if inner.conflict.as_ref() != Some(&seen) {
                return Err(Error::Conflict);
            }
            if now != seen {
                inner.conflict = Some(now);
                return Err(Error::Conflict);
            }
            match seen {
                Some(stored) if theirs => {
                    fits(&stored.content)?;
                    inner.change(stored.content.clone())?;
                    let edit = inner.edit;
                    inner.stored(stored, edit);
                },
                seen => {
                    inner.base = seen;
                    inner.saved_edit = None;
                    inner.conflict = None;
                },
            }
            inner.snapshot()
        };
        self.keep_draft()?;
        Ok(snapshot)
    }

    /// Keep the draft privately for [`Documents::recover`], or remove it when
    /// the store has it all. Call after a pause in typing. Saves do so too.
    pub fn keep_draft(&self) -> Result<(), Error> {
        self.draft_in(&lock(&self.0.drafts))
    }

    /// Draft writes follow each other while `_order` is held.
    fn draft_in(&self, _order: &MutexGuard<'_, ()>) -> Result<(), Error> {
        let Some(drafts) = &self.0.owner.drafts else {
            return Ok(());
        };
        let (id, draft) = {
            let inner = self.live()?;
            let draft = (inner.saved_edit != Some(inner.edit) || inner.conflict.is_some())
                .then(|| (inner.base.clone(), inner.content.clone()));
            (inner.claim.id.clone(), draft)
        };
        match draft {
            Some((base, content)) => drafts.keep(&id, &Draft {
                base,
                content: content.to_vec(),
            }),
            None => drafts.remove(&id),
        }
    }

    /// Close the document for every clone and leave unsaved edits in their
    /// draft, for [`Documents::recover`]. It stays open when that fails, and
    /// with `Conflict` when there is nowhere to keep a draft.
    pub fn suspend(&self) -> Result<(), Error> {
        let order = lock(&self.0.drafts);
        let (edit, _) = self.content();
        self.draft_in(&order)?;
        let mut inner = self.idle()?;
        if inner.edit != edit {
            return Err(Error::Busy);
        }
        if inner.state() != DocumentState::Clean && self.0.owner.drafts.is_none() {
            return Err(Error::Conflict);
        }
        self.end(&mut inner);
        Ok(())
    }

    /// Close the document for every clone. Returns `Conflict` and leaves it
    /// open when that would lose edits, unless `discard`.
    pub fn close(&self, discard: bool) -> Result<(), Error> {
        let _order = lock(&self.0.drafts);
        let mut inner = self.idle()?;
        if inner.state() != DocumentState::Clean && !discard {
            return Err(Error::Conflict);
        }
        if let Some(drafts) = &self.0.owner.drafts {
            drafts.remove(&inner.claim.id)?;
        }
        self.end(&mut inner);
        Ok(())
    }

    fn end(&self, inner: &mut Inner) {
        inner.closed = true;
        lock(&self.0.owner.open).remove(&inner.claim.id);
        // A later open may claim the same ID before the last clone is gone.
        inner.claim.id = ObjectId::random();
    }
}

/// Leaves the saving state on every path, a panicking store included.
struct Saving<'a> {
    document: &'a Document,
    edit: EditRevision,
    pending: bool,
}

impl<'a> Saving<'a> {
    fn new(document: &'a Document, edit: EditRevision) -> Self {
        Self {
            document,
            edit,
            pending: true,
        }
    }

    fn finish<T>(
        mut self,
        done: impl FnOnce(&mut Inner, EditRevision) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.pending = false;
        let mut inner = lock(&self.document.0.inner);
        inner.saving = false;
        done(&mut inner, self.edit)
    }
}

impl Drop for Saving<'_> {
    fn drop(&mut self) {
        if self.pending {
            lock(&self.document.0.inner).saving = false;
        }
    }
}

fn fits(content: &[u8]) -> Result<(), Error> {
    if content.len() > MAX_DOCUMENT_BYTES {
        return Err(Error::TooLarge);
    }
    Ok(())
}

fn revision(stored: Option<&Stored>) -> Option<Revision> {
    stored.map(|stored| stored.revision.clone())
}
