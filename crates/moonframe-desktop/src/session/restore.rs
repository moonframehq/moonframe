//! Restore order and what became of each entry.
use {
    super::{
        Checkpoint, DocumentEntry, EntryId, Placement, ProviderEntry, SessionPolicy, ViewEntry,
    },
    crate::{Error, ObjectRef},
    serde::{Deserialize, Serialize},
    std::collections::BTreeMap,
};

/// How an entry came back. Everything but `Ready` and `Changed` is shown as
/// a placeholder in the restored layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    // keep-sorted start
    /// Available at another revision than the checkpoint named.
    Changed,
    /// Needs the person's permission again. See [`RestoredSession::authorize`].
    Denied,
    /// The owner answered and no longer has it.
    Missing,
    /// The owner is not running.
    Offline,
    Ready,
    /// This build does not know the view, its version or its state.
    Unsupported,
    // keep-sorted end
}

impl Availability {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Changed => "changed",
            Self::Missing => "missing",
            Self::Denied => "denied",
            Self::Offline => "offline",
            Self::Unsupported => "unsupported",
        }
    }

    pub const fn is_available(self) -> bool {
        matches!(self, Self::Ready | Self::Changed)
    }

    fn of(error: Error) -> Self {
        match error {
            Error::Stale => Self::Missing,
            Error::Denied => Self::Denied,
            Error::Unsupported | Error::Invalid | Error::TooLarge => Self::Unsupported,
            _ => Self::Offline,
        }
    }
}

/// The host's side of a restore. It gets references and layout only: start
/// nothing, read no content and leave the focus where it is. Ask for access
/// only in answer to [`RestoredSession::authorize`].
pub trait RestoreHost {
    /// Whether this owner is here: `Unavailable` when it is not running.
    fn provider(&mut self, entry: &ProviderEntry) -> Result<(), Error>;
    /// Look the object up with access that already exists. `Denied` when it
    /// takes the person, `Stale` when it is gone. `asked` is true when the
    /// person just chose to authorize it.
    fn document(&mut self, entry: &DocumentEntry, asked: bool) -> Result<ObjectRef, Error>;
    /// Show the view, with a placeholder for a document that is not
    /// available. Called again when [`RestoredSession::authorize`] changes it.
    fn view(
        &mut self,
        entry: &ViewEntry,
        document: Option<(Availability, Option<&ObjectRef>)>,
    ) -> Result<(), Error>;
    /// Place the view's window without activating it.
    fn place(&mut self, placement: &Placement) -> Result<(), Error>;
}

/// The result, kept to authorize documents later. Not serializable.
pub struct RestoredSession {
    checkpoint: Checkpoint,
    policy: SessionPolicy,
    documents: BTreeMap<EntryId, (Availability, Option<ObjectRef>)>,
    views: BTreeMap<EntryId, Availability>,
}

impl RestoredSession {
    /// Restore providers, documents, views, then placements. One that fails
    /// is reported and stops nothing else.
    pub fn restore(
        checkpoint: Checkpoint,
        policy: &SessionPolicy,
        host: &mut dyn RestoreHost,
    ) -> Self {
        let mut session = Self {
            checkpoint,
            policy: policy.clone(),
            documents: BTreeMap::new(),
            views: BTreeMap::new(),
        };
        let providers: BTreeMap<ProviderEntry, Result<(), Error>> = session
            .checkpoint
            .providers
            .iter()
            .map(|entry| (entry.clone(), session.provider(entry, host)))
            .collect();
        for entry in &session.checkpoint.documents {
            let found = providers
                .get(&ProviderEntry::of(&entry.object))
                .copied()
                .unwrap_or(Err(Error::Denied))
                .and_then(|()| host.document(entry, false));
            session
                .documents
                .insert(entry.id.clone(), found_as(entry, found));
        }
        for entry in &session.checkpoint.views {
            let shown = session.show(entry, host);
            session.views.insert(entry.id.clone(), shown);
        }
        for placement in &session.checkpoint.placements {
            if session.views.get(&placement.view) != Some(&Availability::Unsupported) {
                // A window that cannot go back where it was stays where the
                // host opened it.
                let _ = host.place(placement);
            }
        }
        session
    }

    fn provider(&self, entry: &ProviderEntry, host: &mut dyn RestoreHost) -> Result<(), Error> {
        if !self.policy.allows(entry) {
            return Err(Error::Denied);
        }
        host.provider(entry)
    }

    fn show(&self, entry: &ViewEntry, host: &mut dyn RestoreHost) -> Availability {
        if !self.policy.admits(entry) {
            return Availability::Unsupported;
        }
        let document = entry
            .document
            .as_ref()
            .and_then(|id| self.documents.get(id))
            .map(|(available, object)| (*available, object.as_ref()));
        match host.view(entry, document) {
            Ok(()) => document.map_or(Availability::Ready, |(available, _)| available),
            Err(error) => Availability::of(error),
        }
    }

    pub fn checkpoint(&self) -> &Checkpoint {
        &self.checkpoint
    }

    pub fn document(&self, id: &EntryId) -> Option<(Availability, Option<&ObjectRef>)> {
        self.documents
            .get(id)
            .map(|(available, object)| (*available, object.as_ref()))
    }

    pub fn view(&self, id: &EntryId) -> Option<Availability> {
        self.views.get(id).copied()
    }

    /// Ask for one document again because the person chose to, and show the
    /// views on it. The rest of the session is left alone.
    pub fn authorize(
        &mut self,
        id: &EntryId,
        host: &mut dyn RestoreHost,
    ) -> Result<Availability, Error> {
        let entry = self
            .checkpoint
            .documents
            .iter()
            .find(|entry| &entry.id == id)
            .ok_or(Error::Invalid)?;
        let found = self
            .provider(&ProviderEntry::of(&entry.object), host)
            .and_then(|()| host.document(entry, true));
        let found = found_as(entry, found);
        let available = found.0;
        self.documents.insert(id.clone(), found);
        for view in &self.checkpoint.views {
            if view.document.as_ref() == Some(id) {
                let shown = self.show(view, host);
                self.views.insert(view.id.clone(), shown);
            }
        }
        Ok(available)
    }
}

/// An owner may answer with a newer revision, never with another object.
fn found_as(
    entry: &DocumentEntry,
    found: Result<ObjectRef, Error>,
) -> (Availability, Option<ObjectRef>) {
    match found {
        Ok(object) if object == entry.object => (Availability::Ready, Some(object)),
        Ok(object)
            if (&object.origin, &object.provider, &object.kind, &object.id)
                == (
                    &entry.object.origin,
                    &entry.object.provider,
                    &entry.object.kind,
                    &entry.object.id,
                ) =>
        {
            (Availability::Changed, Some(object))
        },
        Ok(_) => (Availability::Denied, None),
        Err(error) => (Availability::of(error), None),
    }
}
