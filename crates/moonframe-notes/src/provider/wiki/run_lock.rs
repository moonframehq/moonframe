//! Whether a wiki run is going on the vault, in this app or another one
//! with the same vault open.
//!
//! An OS lock on `.commonplace/wiki/run.lock`, held by the app whose run it
//! is. The system lets it go when that app dies, so nothing has to judge
//! whether a lock is stale. The file holds a byte while a run goes: a lock
//! nobody holds on a file that is not empty is a run that was cut short, and
//! what it wrote is still to be salvaged.
//!
//! On a disk without file locks, only this app's own runs are known.

use {
    crate::Error,
    std::{
        fs::{self, File, OpenOptions, TryLockError},
        io::{ErrorKind, Write as _},
        path::{Path, PathBuf},
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        thread,
        time::Duration,
    },
};

const FOLDER: &str = ".commonplace/wiki";
const LOCK_FILE: &str = ".commonplace/wiki/run.lock";

/// Tries for the lock while another app only looks at it, or decides a run,
/// both short. A run going holds it for minutes and is not waited for.
const ATTEMPTS: usize = 10;
const BACKOFF: Duration = Duration::from_millis(20);

/// The wiki run on the vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::provider) enum Going {
    /// None.
    No,
    /// This app's.
    Here,
    /// Another app's.
    Elsewhere,
    /// Another app's, which quit before it ended.
    CutShort,
}

#[derive(Clone)]
pub(in crate::provider) struct RunLock(Arc<Mutex<Inner>>);

struct Inner {
    root: PathBuf,
    path: PathBuf,
    /// The locked file, while a claim or a run of this app's needs it.
    file: Option<File>,
    claims: usize,
    running: bool,
    /// Another app's run was seen, and its end not yet.
    awaited: bool,
}

/// Keeps other apps from starting or deciding a run until dropped.
pub(in crate::provider) struct Claim(RunLock);

impl Drop for Claim {
    fn drop(&mut self) {
        let mut inner = self.0.inner();
        inner.claims = inner.claims.saturating_sub(1);
        inner.let_go();
    }
}

impl RunLock {
    pub(in crate::provider) fn new(root: &Path) -> Self {
        Self(Arc::new(Mutex::new(Inner {
            root: root.to_path_buf(),
            path: root.join(LOCK_FILE),
            file: None,
            claims: 0,
            running: false,
            awaited: false,
        })))
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the lock to begin, end or decide a run; refused while another
    /// app has it.
    pub(in crate::provider) fn claim(&self) -> Result<Claim, Error> {
        let mut inner = self.inner();
        if inner.file.is_none() {
            inner.file = inner.take()?;
        }
        inner.claims += 1;
        drop(inner);
        Ok(Claim(self.clone()))
    }

    /// Marks a run of this app's as going, or ended. Called with a claim.
    pub(in crate::provider) fn run(&self, going: bool) {
        let mut inner = self.inner();
        inner.running = going;
        if let Err(error) = inner.mark(going) {
            tracing::warn!(target: "commonplace", %error, "the wiki run's lock file could not be written");
        }
        inner.let_go();
    }

    pub(in crate::provider) fn going(&self) -> Going {
        let mut inner = self.inner();
        if inner.running {
            return Going::Here;
        }
        // Ours for now, so nobody else's.
        if inner.claims > 0 {
            return Going::No;
        }
        let going = inner.look();
        inner.awaited |= going != Going::No;
        going
    }

    /// For each tick: `Some` while another app's run was seen and its end
    /// was not. Looks at no file otherwise.
    pub(in crate::provider) fn awaited(&self) -> Option<Going> {
        if !self.inner().awaited {
            return None;
        }
        let going = self.going();
        if going == Going::No {
            self.inner().awaited = false;
        }
        Some(going)
    }
}

impl Inner {
    fn take(&mut self) -> Result<Option<File>, Error> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        if !self.own_folder() {
            return Err(Error::Invalid(format!(
                "{LOCK_FILE} is not in the vault's own folder"
            )));
        }
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).write(true);
        no_follow(&mut options);
        let file = options.open(&self.path)?;
        if !file.metadata()?.is_file() {
            return Err(Error::Invalid(format!("{LOCK_FILE} is not a plain file")));
        }
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                thread::sleep(BACKOFF);
            }
            match file.try_lock() {
                Ok(()) => return Ok(Some(file)),
                Err(TryLockError::WouldBlock) => {},
                Err(TryLockError::Error(error)) if error.kind() == ErrorKind::Unsupported => {
                    return Ok(None);
                },
                Err(TryLockError::Error(error)) => return Err(error.into()),
            }
        }
        self.awaited = true;
        Err(Error::Invalid(
            "a wiki run is going in another app with this vault open; try again once it ends"
                .to_string(),
        ))
    }

    /// Who has the lock, without keeping it: shared, so apps looking at the
    /// same time do not take each other for a run.
    fn look(&self) -> Going {
        if !self.own_folder() {
            return Going::No;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        no_follow(&mut options);
        let Ok(file) = options.open(&self.path) else {
            return Going::No;
        };
        if !file.metadata().is_ok_and(|meta| meta.is_file()) {
            return Going::No;
        }
        match file.try_lock_shared() {
            Ok(()) if file.metadata().is_ok_and(|meta| meta.len() > 0) => Going::CutShort,
            Err(TryLockError::WouldBlock) => Going::Elsewhere,
            _ => Going::No,
        }
    }

    /// Whether the lock's folder is the vault's own, and not a link leading
    /// elsewhere, where it would lock and empty a file that is not ours.
    fn own_folder(&self) -> bool {
        let Some(folder) = self.path.parent() else {
            return false;
        };
        let real = self.root.canonicalize().map(|root| root.join(FOLDER));
        matches!((folder.canonicalize(), real), (Ok(folder), Ok(real)) if folder == real)
    }

    fn mark(&mut self, going: bool) -> Result<(), Error> {
        let Some(file) = &mut self.file else {
            return Ok(());
        };
        if !going {
            file.set_len(0)?;
        } else if file.metadata()?.len() == 0 {
            file.write_all(b"1")?;
        }
        Ok(())
    }

    fn let_go(&mut self) {
        if self.claims == 0 && !self.running {
            self.file = None;
        }
    }
}

/// Never through a link: one planted here would lock, or make, a file
/// anywhere. Unix refuses to open one; Windows opens the link itself, which
/// is no plain file, so whoever opens it looks.
fn no_follow(options: &mut OpenOptions) {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(options, libc::O_NOFOLLOW);
    #[cfg(windows)]
    {
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        std::os::windows::fs::OpenOptionsExt::custom_flags(options, FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(not(any(unix, windows)))]
    let _ = options;
}
