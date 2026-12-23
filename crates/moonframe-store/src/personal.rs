//! Private host storage, separate from mod state and topics. Work completes
//! on a worker. Post the result back to the owning workspace's event queue.
use {
    moonframe_core::{
        Workspace,
        personal::{Change, Conflict, Key, Layer},
    },
    std::{io, path::PathBuf, thread},
};

// keep-sorted start
mod file;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
// keep-sorted end

#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error(transparent)]
    Conflict(#[from] Conflict),
    #[error("invalid or unsupported personal settings file")]
    InvalidFile,
    #[error("cannot access private settings")]
    Io(#[from] io::Error),
    // keep-sorted end
}

#[derive(Clone, Debug)]
pub struct Profile {
    directory: PathBuf,
    app: String,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    profile: Profile,
    revision: u64,
    layer: Layer,
}

type Result<T> = std::result::Result<T, Error>;

fn dispatch(
    task: impl FnOnce() -> Result<Snapshot> + Send + 'static,
    done: impl FnOnce(Result<Snapshot>) + Send + 'static,
) -> Result<()> {
    thread::Builder::new()
        .name("personal-ui".into())
        .spawn(move || done(task()))?;
    Ok(())
}

impl Profile {
    /// Pass the trusted state directory and the profile-qualified application
    /// ID. Do not derive either argument from a view or agent request.
    pub fn new(directory: PathBuf, app: String) -> Result<Self> {
        Layer::new(directory.clone(), app.clone(), 0, Vec::new())?;
        Ok(Self { directory, app })
    }

    /// No file is created until the first approved write.
    pub fn load(&self, done: impl FnOnce(Result<Snapshot>) + Send + 'static) -> Result<()> {
        let profile = self.clone();
        dispatch(move || profile.read(), done)
    }

    fn snapshot(&self, revision: u64, changes: Vec<Change>) -> Result<Snapshot> {
        Ok(Snapshot {
            profile: self.clone(),
            revision,
            layer: Layer::new(self.directory.clone(), self.app.clone(), revision, changes)?,
        })
    }
}

impl Snapshot {
    pub fn changes(&self) -> &[Change] {
        self.layer.changes()
    }

    /// Call on the workspace thread. The result identifies affected owners.
    pub fn install(&self, ws: &mut Workspace) -> Result<Vec<String>> {
        Ok(self.layer.install(ws)?)
    }

    /// Only after host authorization. The workspace rechecks the baseline
    /// again on installation in case the view changed during the write.
    pub fn set(
        &self,
        ws: &Workspace,
        change: Change,
        done: impl FnOnce(Result<Snapshot>) + Send + 'static,
    ) -> Result<()> {
        self.layer.check(ws, &change)?;
        let mut next = self.changes().to_vec();
        if let Some(old) = next.iter_mut().find(|old| old.key == change.key) {
            *old = change;
        } else {
            next.push(change);
        }
        self.commit(next, done)
    }

    /// Reset remains available for a vanished or ambiguous target.
    pub fn reset(
        &self,
        key: &Key,
        done: impl FnOnce(Result<Snapshot>) + Send + 'static,
    ) -> Result<()> {
        let mut next = self.changes().to_vec();
        next.retain(|c| c.key != *key);
        if next.len() == self.changes().len() {
            return Err(Conflict::Missing.into());
        }
        self.commit(next, done)
    }

    fn commit(
        &self,
        changes: Vec<Change>,
        done: impl FnOnce(Result<Snapshot>) + Send + 'static,
    ) -> Result<()> {
        let revision = self.revision.checked_add(1).ok_or(Error::InvalidFile)?;
        let next = self.profile.snapshot(revision, changes)?;
        let old = self.clone();
        dispatch(
            move || {
                old.publish(&next)?;
                Ok(next)
            },
            done,
        )
    }
}
