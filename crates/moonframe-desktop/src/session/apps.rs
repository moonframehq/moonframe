//! Independent checkpoints for explicitly paired application instances.
use {
    super::{
        Availability, Checkpoint, DocumentEntry, Placement, ProviderEntry, RestoreHost,
        RestoredSession, SessionDisplay, SessionFile, ViewEntry,
    },
    crate::{AppId, AppIdentity, DesktopRuntime, Error, InstanceId, ObjectRef},
    std::collections::BTreeMap,
};

/// One trusted worker's opt-in sessions. Supply a private, distinct file and
/// a host adapter per app. Neither routing nor identity comes from the file.
/// The adapter must follow [`RestoreHost`]'s no-prompt, no-activation contract.
#[derive(Default)]
pub struct AppSessions(BTreeMap<AppId, Owner>);

struct Owner {
    identity: AppIdentity,
    instance: InstanceId,
    generation: u64,
    file: SessionFile,
    host: Box<dyn RestoreHost + Send>,
    state: State,
}

// A peer may join the session after this owner has saved its live views.
// Retrying the group must never place those views a second time.
enum State {
    Pending,
    Restored(Box<RestoredSession>),
    Saved(u64),
}

impl Owner {
    fn restore(&mut self, displays: &[SessionDisplay]) -> Result<u64, Error> {
        match &self.state {
            State::Restored(session) => return Ok(session.checkpoint().revision()),
            State::Saved(revision) => return Ok(*revision),
            State::Pending => {},
        }
        let checkpoint = self.file.load()?.unwrap_or_default();
        let revision = checkpoint.revision();
        self.state = State::Restored(Box::new(RestoredSession::restore(
            checkpoint,
            self.file.policy(),
            &mut Positioned {
                host: self.host.as_mut(),
                displays,
            },
        )));
        Ok(revision)
    }

    fn check(&self, runtime: &DesktopRuntime, app: &AppId) -> Result<(), Error> {
        if runtime.session_generation(app, &self.identity, &self.instance)? != self.generation {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

impl AppSessions {
    /// Pair a live instance with the app and identity expected by trusted
    /// configuration. A missing or mismatched owner never sees the file.
    /// Use canonical, non-aliasing paths. Bind once per app, even if multiple
    /// instances are running.
    pub fn bind(
        &mut self,
        runtime: &DesktopRuntime,
        app: AppId,
        identity: AppIdentity,
        instance: InstanceId,
        file: SessionFile,
        host: impl RestoreHost + Send + 'static,
    ) -> Result<(), Error> {
        let generation = runtime.session_generation(&app, &identity, &instance)?;
        if self.0.contains_key(&app) || self.0.values().any(|owner| owner.file.path == file.path) {
            return Err(Error::Conflict);
        }
        self.0.insert(app, Owner {
            identity,
            instance,
            generation,
            file,
            host: Box::new(host),
            state: State::Pending,
        });
        Ok(())
    }

    /// Discard the adapter and all in-memory results on disconnect or reload.
    /// Bind a fresh adapter for the replacement.
    pub fn unbind(&mut self, app: &AppId) {
        self.0.remove(app);
    }

    /// Load once per binding. Return independent revisions (zero for a new
    /// session) or errors. Repeating this to retry a failed owner leaves live
    /// views and their positions alone. Pass primary display first.
    pub fn restore(
        &mut self,
        runtime: &DesktopRuntime,
        displays: &[SessionDisplay],
    ) -> BTreeMap<AppId, Result<u64, Error>> {
        self.0
            .iter_mut()
            .map(|(app, owner)| {
                let result = owner
                    .check(runtime, app)
                    .and_then(|()| owner.restore(displays));
                (app.clone(), result)
            })
            .collect()
    }

    /// Inspect the last restore for this live owner only.
    pub fn session(
        &self,
        runtime: &DesktopRuntime,
        app: &AppId,
    ) -> Result<&RestoredSession, Error> {
        let owner = self.0.get(app).ok_or(Error::Unavailable)?;
        owner.check(runtime, app)?;
        match &owner.state {
            State::Restored(session) => Ok(session),
            _ => Err(Error::Stale),
        }
    }

    /// Only on a fresh user action. Pass the exact document shown when
    /// offering Allow, so a reused entry ID cannot redirect the request.
    pub fn authorize(
        &mut self,
        runtime: &DesktopRuntime,
        app: &AppId,
        shown: &DocumentEntry,
    ) -> Result<Availability, Error> {
        let owner = self.0.get_mut(app).ok_or(Error::Unavailable)?;
        owner.check(runtime, app)?;
        let State::Restored(session) = &mut owner.state else {
            return Err(Error::Stale);
        };
        if !session.checkpoint().documents.contains(shown) {
            return Err(Error::Stale);
        }
        session.authorize(&shown.id, owner.host.as_mut())
    }

    /// Compare and swap one owner's checkpoint. A successful replacement
    /// invalidates its previous restore and pending authorization choices.
    /// Save at the end of the session. To read again, bind a fresh adapter.
    pub fn save(
        &mut self,
        runtime: &DesktopRuntime,
        app: &AppId,
        expected: u64,
        checkpoint: Checkpoint,
    ) -> Result<u64, Error> {
        let owner = self.0.get_mut(app).ok_or(Error::Unavailable)?;
        owner.check(runtime, app)?;
        let revision = owner.file.save(expected, checkpoint)?;
        owner.state = State::Saved(revision);
        Ok(revision)
    }
}

// Only placement changes. RestoredSession keeps the original checkpoint,
// including its old screen, so temporary display loss never rewrites it.
struct Positioned<'a> {
    host: &'a mut dyn RestoreHost,
    displays: &'a [SessionDisplay],
}

impl RestoreHost for Positioned<'_> {
    fn provider(&mut self, entry: &ProviderEntry) -> Result<(), Error> {
        self.host.provider(entry)
    }

    fn document(&mut self, entry: &DocumentEntry, asked: bool) -> Result<ObjectRef, Error> {
        self.host.document(entry, asked)
    }

    fn view(
        &mut self,
        entry: &ViewEntry,
        document: Option<(Availability, Option<&ObjectRef>)>,
    ) -> Result<(), Error> {
        self.host.view(entry, document)
    }

    fn place(&mut self, saved: &Placement) -> Result<(), Error> {
        let fitted = saved.fit(self.displays).ok_or(Error::Unavailable)?;
        self.host.place(&fitted)
    }
}
