//! Where kept sign-ins are saved: where the app keeps its secrets (the
//! system's keyring where the build may use it, else a private `0600`
//! file), never in WebKit's own cookie file. Reads and writes may block,
//! so they run off the main thread ([`super::writer`]).

use {
    super::record::{self, Kept, Saved},
    herdr_credentials::{LIMIT, Store, file, keyring_read, keyring_save},
    moonframe_providers::signed,
    secrecy::{ExposeSecret as _, SecretString},
    std::{
        ffi::CString,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    },
};

/// The keyring service kept sign-ins are under; the account is the app's
/// folder for its profile.
const SERVICE: &str = "Moonframe browser sign-ins";
/// The private file's name, in its folder.
const FILE: &str = "sign-ins.json";
/// The file every instance of the app locks while it reads and saves.
const LOCK: &str = "sign-ins.lock";

/// Milliseconds since the Unix epoch, never the same twice in this run, so
/// a read begun after a forget is always stamped after it.
pub(super) fn now() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    let clock = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        });
    let mut last = LAST.load(Ordering::Relaxed);
    loop {
        let next = clock.max(last.saturating_add(1));
        match LAST.compare_exchange_weak(last, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return next,
            Err(seen) => last = seen,
        }
    }
}

fn validate(text: &SecretString) -> Result<(), herdr_credentials::Error> {
    if record::valid(text.expose_secret(), LIMIT) {
        Ok(())
    } else {
        Err(herdr_credentials::Error::Policy)
    }
}

/// One profile's saved sign-ins.
#[derive(Clone)]
pub(super) struct Vault {
    store: Store,
    /// The private file's folder, when that is the store.
    folder: PathBuf,
    /// The keyring's account: the folder's whole path, which names the
    /// app as well as its profile, so no two apps share one.
    account: String,
}

impl Vault {
    /// The sign-ins kept in `folder`, or under its path in the keyring.
    pub(super) fn new(folder: PathBuf) -> Self {
        Self {
            store: Store::for_owner(false, signed::SIGNED),
            account: folder.to_string_lossy().into_owned(),
            folder,
        }
    }

    /// Runs `work` while no other instance of the app reads to save or
    /// saves: one reading what to save, then saving it, is never cut in on.
    /// `None`, without running it, when the lock cannot be taken.
    pub(super) fn locked<R>(&self, work: impl FnOnce() -> R) -> Option<R> {
        let lock = std::fs::create_dir_all(&self.folder)
            .and_then(|()| {
                std::fs::OpenOptions::new()
                    .create(true)
                    .truncate(false)
                    .write(true)
                    .open(self.folder.join(LOCK))
            })
            .and_then(|file| file.lock().map(|()| file));
        let lock = lock.ok()?;
        let done = work();
        drop(lock);
        Some(done)
    }

    fn name() -> CString {
        CString::new(FILE).unwrap_or_default()
    }

    /// The keyring's record, moved there from the private file if a release
    /// from before used that.
    fn read_keyring(&self) -> Result<Option<SecretString>, herdr_credentials::Error> {
        let kept = || keyring_read(SERVICE, &self.account);
        if !signed::ADOPTS {
            return kept();
        }
        signed::adopt(
            (&self.folder, &Self::name()),
            kept,
            || file::read_checked(&self.folder, &Self::name(), validate),
            |text| keyring_save(SERVICE, SERVICE, Some(text), &self.account),
            || self.forget_file(),
        )
    }

    fn forget_file(&self) -> Result<(), herdr_credentials::Error> {
        file::store_checked(&self.folder, &Self::name(), None, true, validate)
    }

    /// What is saved, with the sign-ins still kept. Blocks.
    pub(super) fn read(&self) -> Saved {
        let read = match self.store {
            Store::Keyring => self.read_keyring().map_err(|_| ()),
            // None saved yet: the folder comes with the first save.
            Store::File if !self.folder.is_dir() => Ok(None),
            Store::File => {
                file::read_checked(&self.folder, &Self::name(), validate).map_err(|_| ())
            },
            Store::Environment => Ok(None),
        };
        match read {
            Ok(Some(text)) => record::decode(text.expose_secret(), now()),
            Ok(None) => Saved::default(),
            Err(()) => {
                tracing::warn!("browser: kept sign-ins could not be read");
                Saved::default()
            },
        }
    }

    /// Saves `kept` and when sign-ins were last `forgotten`, or removes the
    /// record when there is neither. Blocks.
    pub(super) fn write(&self, kept: &[Kept], forgotten: u64) {
        let text = record::encode(kept, forgotten, now(), LIMIT).map(SecretString::from);
        let written = match self.store {
            Store::Keyring => {
                let save = || keyring_save(SERVICE, SERVICE, text.as_ref(), &self.account);
                let saved = if signed::ADOPTS {
                    signed::change(
                        (&self.folder, &Self::name()),
                        text.is_none(),
                        || keyring_read(SERVICE, &self.account),
                        || file::read_checked(&self.folder, &Self::name(), validate),
                        save,
                        || self.forget_file(),
                    )
                } else {
                    save()
                };
                saved.map_err(|_| ())
            },
            Store::File => std::fs::create_dir_all(&self.folder)
                .map_err(|_| ())
                .and_then(|()| {
                    file::store_checked(&self.folder, &Self::name(), text.as_ref(), true, validate)
                        .map_err(|_| ())
                }),
            Store::Environment => Ok(()),
        };
        if written.is_err() {
            tracing::warn!("browser: kept sign-ins could not be saved");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, crate::browser::kept_cookies::record::merge};

    fn vault(dir: &std::path::Path) -> Vault {
        Vault {
            store: Store::File,
            folder: dir.join("browser-sign-ins"),
            account: "test".to_owned(),
        }
    }

    #[test]
    fn saved_sign_ins_read_back_and_none_removes_them() {
        let dir = tempfile::tempdir().unwrap();
        let vault = vault(dir.path());
        assert_eq!(vault.read(), Saved::default());
        let seen = [("Name", "sid"), ("Value", "1"), ("Domain", "acme.example")]
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        let kept = merge(&[], vec![seen], now());
        vault.write(&kept, 0);
        assert_eq!(vault.read().kept, kept);
        vault.write(&[], 0);
        assert_eq!(vault.read(), Saved::default());
        assert!(!vault.folder.join(FILE).exists());
    }

    /// No lock, no work: a folder that cannot be made holds no lock.
    #[test]
    fn without_the_lock_nothing_runs() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("a-file");
        std::fs::write(&blocked, "").unwrap();
        let unlockable = Vault {
            store: Store::File,
            folder: blocked.join("browser-sign-ins"),
            account: "test".to_owned(),
        };
        assert_eq!(unlockable.locked(|| 1), None);
        assert_eq!(vault(dir.path()).locked(|| 1), Some(1));
    }
}
