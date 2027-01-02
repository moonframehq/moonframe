//! One copy of the app has the account at a time, by a lock on a file. The
//! system lets go of it for a process that ended.

use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// What this process has locked, and as which one: a reload starts the next
/// provider while the last still ends, and that is no other copy of the app.
static HELD: Mutex<Vec<(PathBuf, u32)>> = Mutex::new(Vec::new());

fn held() -> MutexGuard<'static, Vec<(PathBuf, u32)>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Who has the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    /// This claim, until it is dropped.
    Mine,
    /// An earlier provider of this process, which is ending.
    Here,
    /// Another copy of the app.
    Elsewhere,
}

pub(crate) struct Claim {
    file: File,
    at: (PathBuf, u32),
    mine: bool,
}

impl Claim {
    pub fn new(path: &Path, process: u32) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        Ok(Self {
            file,
            at: (path.to_owned(), process),
            mine: false,
        })
    }

    /// Takes the account if nobody has it. Never waits.
    pub fn look(&mut self) -> io::Result<Held> {
        // Kept throughout, so the list and the lock always agree.
        let mut held = held();
        match self.file.try_lock() {
            Ok(()) => {
                if !self.mine {
                    self.mine = true;
                    held.push(self.at.clone());
                }
                Ok(Held::Mine)
            },
            Err(TryLockError::WouldBlock) if held.contains(&self.at) => Ok(Held::Here),
            Err(TryLockError::WouldBlock) => Ok(Held::Elsewhere),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if !self.mine {
            return;
        }
        let mut held = held();
        // Closing the file lets go as well, but only after this.
        if let Err(error) = self.file.unlock() {
            tracing::warn!("gmail: the account is still locked: {error}");
        }
        held.retain(|at| *at != self.at);
    }
}
