//! One session file shared by the windows and processes of one host.
use {
    super::{Checkpoint, MAX_SESSION_BYTES, SessionPolicy, migrate},
    crate::{Error, files},
    std::{
        fs,
        path::{Path, PathBuf},
    },
};

/// Compare-and-swap storage for a [`Checkpoint`]. Every call does file I/O.
///
/// A save names the revision it was made from. Of two windows that read the
/// same one, the second save returns `Conflict` and changes nothing: load,
/// take over the other window's entries and save again.
pub struct SessionFile {
    pub(super) path: PathBuf,
    policy: SessionPolicy,
}

impl SessionFile {
    pub fn new(path: impl Into<PathBuf>, policy: SessionPolicy) -> Self {
        Self {
            path: path.into(),
            policy,
        }
    }

    pub fn policy(&self) -> &SessionPolicy {
        &self.policy
    }

    /// The last checkpoint, migrated in memory, or `None` before the first.
    /// A newer version is `Unsupported` and a damaged file `Invalid`. Neither
    /// is ever written over.
    pub fn load(&self) -> Result<Option<Checkpoint>, Error> {
        load(&self.path)
    }

    /// Keep `checkpoint` if the file is still at `expected`, 0 for none or
    /// one from before sessions. Returns the new revision.
    pub fn save(&self, expected: u64, mut checkpoint: Checkpoint) -> Result<u64, Error> {
        self.policy.check(&checkpoint)?;
        checkpoint.revision = expected.checked_add(1).ok_or(Error::Unavailable)?;
        let bytes = checkpoint.to_bytes()?;
        if let Some(folder) = self.path.parent() {
            files::folder(folder)?;
        }
        let _lock = files::lock_file(&self.path.with_added_extension("lock"), true)?;
        let current = load(&self.path)?.map_or(0, |current| current.revision);
        if current != expected {
            return Err(Error::Conflict);
        }
        files::write(&self.path, &[&bytes])?;
        Ok(checkpoint.revision)
    }

    /// Move a damaged or newer file out of the way, after a person agreed to
    /// start over. It stays beside the new one.
    pub fn set_aside(&self) -> Result<(), Error> {
        let _lock = files::lock_file(&self.path.with_added_extension("lock"), true)?;
        let aside = self
            .path
            .with_added_extension(format!("{}.old", uuid::Uuid::new_v4()));
        fs::rename(&self.path, aside).map_err(files::code)
    }
}

fn load(path: &Path) -> Result<Option<Checkpoint>, Error> {
    files::open(path)?
        .map(|mut file| migrate(&files::read(&mut file, MAX_SESSION_BYTES)?))
        .transpose()
}
