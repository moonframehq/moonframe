//! Where kept sign-ins are saved: where the app keeps its secrets (the
//! system's keyring where the build may use it, else a private `0600`
//! file), never in WebKit's own cookie file. Reads and writes may block,
//! so they run off the main thread: one writer thread saves each record
//! in the order it was handed, so an older one never lands last.

use {
    super::record::{self, Kept},
    herdr_credentials::{LIMIT, Store, file, keyring_read, keyring_save},
    secrecy::{ExposeSecret as _, SecretString},
    std::{
        ffi::CString,
        path::PathBuf,
        sync::{Arc, Condvar, Mutex, mpsc},
        time::{Duration, SystemTime, UNIX_EPOCH},
    },
};

/// The keyring service kept sign-ins are under; the account is the app's
/// folder for its profile.
const SERVICE: &str = "Moonframe browser sign-ins";
/// The private file's name, in its folder.
const FILE: &str = "sign-ins.json";
/// How long quitting waits for the last save.
const FLUSH: Duration = Duration::from_secs(1);

/// Seconds since the Unix epoch.
pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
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
            store: Store::for_policy(false),
            account: folder.to_string_lossy().into_owned(),
            folder,
        }
    }

    fn name() -> CString {
        CString::new(FILE).unwrap_or_default()
    }

    /// The sign-ins still due. Blocks.
    pub(super) fn read(&self) -> Vec<Kept> {
        let read = match self.store {
            Store::Keyring => keyring_read(SERVICE, &self.account).map_err(|_| ()),
            // None saved yet: the folder comes with the first save.
            Store::File if !self.folder.is_dir() => Ok(None),
            Store::File => {
                file::read_checked(&self.folder, &Self::name(), validate).map_err(|_| ())
            },
            Store::Environment => Ok(None),
        };
        match read {
            Ok(Some(text)) => record::decode(text.expose_secret(), now()),
            Ok(None) => Vec::new(),
            Err(()) => {
                tracing::warn!("browser: kept sign-ins could not be read");
                Vec::new()
            },
        }
    }

    /// Saves `kept`, or removes the record when there are none. Blocks.
    fn write(&self, kept: &[Kept]) {
        let text = record::encode(kept, now(), LIMIT).map(SecretString::from);
        let written = match self.store {
            Store::Keyring => {
                keyring_save(SERVICE, SERVICE, text.as_ref(), &self.account).map_err(|_| ())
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

/// The records handed to the writer thread and not yet saved.
type Pending = Arc<(Mutex<usize>, Condvar)>;

/// Saves the records it is handed on a thread of its own, in order; its
/// copies hand theirs to the same thread.
#[derive(Clone)]
pub(super) struct Writer {
    sender: mpsc::Sender<Vec<Kept>>,
    pending: Pending,
}

impl Writer {
    pub(super) fn new(vault: Vault) -> Self {
        let (sender, records) = mpsc::channel::<Vec<Kept>>();
        let pending: Pending = Arc::default();
        let done = pending.clone();
        let started = std::thread::Builder::new()
            .name("kept-sign-ins".to_owned())
            .spawn(move || {
                while let Ok(mut kept) = records.recv() {
                    let mut taken = 1;
                    // Only the latest of a burst needs saving.
                    while let Ok(later) = records.try_recv() {
                        kept = later;
                        taken += 1;
                    }
                    vault.write(&kept);
                    let (count, settled) = &*done;
                    if let Ok(mut count) = count.lock() {
                        *count = count.saturating_sub(taken);
                        settled.notify_all();
                    }
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "browser: kept sign-ins cannot be saved");
        }
        Self { sender, pending }
    }

    /// Saves `kept` soon, after every record handed before it.
    pub(super) fn save(&self, kept: Vec<Kept>) {
        let (count, _) = &*self.pending;
        if let Ok(mut count) = count.lock() {
            *count += 1;
        }
        if self.sender.send(kept).is_err()
            && let Ok(mut count) = count.lock()
        {
            *count = count.saturating_sub(1);
        }
    }

    /// Waits, a second at most, for every record handed to be saved.
    pub(super) fn flush(&self) {
        let (count, settled) = &*self.pending;
        if let Ok(count) = count.lock() {
            let _ = settled.wait_timeout_while(count, FLUSH, |count| *count > 0);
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
            folder: dir.join("browser-storage"),
            account: "test".to_owned(),
        }
    }

    #[test]
    fn saved_sign_ins_read_back_and_none_removes_them() {
        let dir = tempfile::tempdir().unwrap();
        let vault = vault(dir.path());
        assert!(vault.read().is_empty());
        let seen = [("Name", "sid"), ("Value", "1"), ("Domain", "acme.example")]
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect();
        let kept = merge(&[], vec![seen], now());
        let writer = Writer::new(vault.clone());
        writer.save(kept.clone());
        writer.flush();
        assert_eq!(vault.read(), kept);
        writer.save(Vec::new());
        writer.flush();
        assert!(vault.read().is_empty());
        assert!(!vault.folder.join(FILE).exists());
    }
}
