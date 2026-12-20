use {
    super::*,
    crate::{Auth, AuthError, ExposeSecret},
    std::{cell::Cell, io, path::PathBuf, process::Command, rc::Rc, sync::Mutex},
};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;
const ACCOUNT: &str = "synthetic@example.org";
// A concurrent fork can briefly inherit another test's locked descriptor until
// exec closes it. Keep process creation separate from drop/reacquire assertions.
static PROCESS_TEST: Mutex<()> = Mutex::new(());

struct SharedStore {
    root: PathBuf,
    accesses: Rc<Cell<usize>>,
}

impl SharedStore {
    fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            accesses: Rc::new(Cell::new(0)),
        }
    }

    fn check_locked(&self, account: &str) {
        assert!(
            matches!(lock_record(&self.root, account), Err(error) if error.kind() == io::ErrorKind::WouldBlock),
            "credential access must occur while holding the shared account lock"
        );
        self.accesses.set(self.accesses.get() + 1);
    }
}

impl CredentialStore for SharedStore {
    type Error = io::Error;
    type Guard = File;

    fn lock(&self, account: &str) -> io::Result<File> {
        lock_record(&self.root, account)
    }
    fn load(&self, account: &str) -> io::Result<Option<SecretString>> {
        self.check_locked(account);
        match std::fs::read_to_string(self.root.join("record.json")) {
            Ok(record) => Ok(Some(record.into())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
    fn save(&self, account: &str, secret: &SecretString) -> io::Result<()> {
        self.check_locked(account);
        std::fs::write(self.root.join("record.json"), secret.expose_secret())
    }
    fn delete(&self, account: &str) -> io::Result<()> {
        self.check_locked(account);
        std::fs::remove_file(self.root.join("record.json"))
    }
}

#[test]
fn independent_auth_instances_lock_before_any_read_write_or_network() -> Result {
    let _serial = PROCESS_TEST.lock().map_err(|error| error.to_string())?;
    let directory = tempfile::tempdir()?;
    let owner = SharedStore::new(directory.path());
    let contender = SharedStore::new(directory.path());
    let accesses = Rc::clone(&contender.accesses);
    let held = owner.lock(ACCOUNT)?;
    let auth = Auth::new(contender);
    // Including authorize proves contention fails before browser/network work.
    for result in [
        auth.password(ACCOUNT, "synthetic".into()),
        auth.credentials(ACCOUNT).map(|_| ()),
        auth.disconnect(ACCOUNT),
        auth.authorize(ACCOUNT),
    ] {
        assert!(
            matches!(result, Err(AuthError::Credentials(error)) if error.kind() == io::ErrorKind::WouldBlock)
        );
    }
    assert_eq!(
        accesses.get(),
        0,
        "contention must fail before touching credentials"
    );
    // Different credential records are independent, including formerly
    // colliding filename-sanitization inputs and differently cased identities.
    drop(owner.lock("other@example.org")?);
    drop(owner.lock("Synthetic@example.org")?);
    let punctuation = owner.lock("a+b@example.org")?;
    drop(owner.lock("a_b@example.org")?);
    drop(punctuation);
    drop(held);
    auth.password(ACCOUNT, "synthetic".into())
        .map_err(|error| format!("password after release: {error:?}"))?;
    let second = Auth::new(SharedStore::new(directory.path()));
    assert_eq!(
        second
            .credentials(ACCOUNT)
            .map_err(|error| format!("read after password: {error:?}"))?
            .value
            .expose_secret(),
        "synthetic"
    );
    second
        .disconnect(ACCOUNT)
        .map_err(|error| format!("disconnect after read: {error:?}"))?;
    assert!(auth.credentials(ACCOUNT).is_err());
    // The error path above must release its guard too.
    drop(owner.lock(ACCOUNT)?);
    Ok(())
}

fn child(root: &Path, blocked: bool) -> Result {
    let result = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "credentials::tests::lock_process_probe",
            "--nocapture",
        ])
        .env("MOONMAIL_TEST_LOCK_ROOT", root)
        .env(
            "MOONMAIL_TEST_LOCK_BLOCKED",
            if blocked { "1" } else { "0" },
        )
        .output()?;
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
    Ok(())
}

#[test]
fn lock_process_probe() -> Result {
    let Some(root) = std::env::var_os("MOONMAIL_TEST_LOCK_ROOT") else {
        return Ok(());
    };
    let lock = lock_record(Path::new(&root), ACCOUNT);
    if std::env::var("MOONMAIL_TEST_LOCK_BLOCKED")? == "1" {
        assert!(matches!(lock, Err(error) if error.kind() == io::ErrorKind::WouldBlock));
    } else {
        drop(lock?);
    }
    Ok(())
}

#[test]
fn lock_contends_across_processes_and_keeps_a_stable_inode_after_release() -> Result {
    let _serial = PROCESS_TEST.lock().map_err(|error| error.to_string())?;
    let directory = tempfile::tempdir()?;
    let held = lock_record(directory.path(), ACCOUNT)?;
    child(directory.path(), true)?;
    let paths = std::fs::read_dir(directory.path())?.collect::<io::Result<Vec<_>>>()?;
    assert_eq!(paths.len(), 1);
    let path = paths[0].path();
    drop(held);
    assert!(path.exists(), "released locks must never be unlinked");
    child(directory.path(), false)?;
    // Acquiring via a pre-opened descriptor still contends with a new holder.
    let previous = OpenOptions::new().read(true).write(true).open(&path)?;
    let held = lock_record(directory.path(), ACCOUNT)?;
    assert_eq!(
        previous
            .try_lock_exclusive()
            .err()
            .ok_or("lock unexpectedly acquired")?
            .kind(),
        io::ErrorKind::WouldBlock
    );
    drop(held);
    previous.try_lock_exclusive()?;
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn a_background_session_is_named_rather_than_reported_raw() {
    let denied = security_framework::base::Error::from_code(macos::INTERACTION_NOT_ALLOWED);
    let error = macos::failed("save", ACCOUNT, denied);
    assert!(matches!(error, KeychainError::NoLoginSession));
    assert!(error.to_string().contains("background session"));

    let other = security_framework::base::Error::from_code(-25299);
    assert!(matches!(
        macos::failed("save", ACCOUNT, other),
        KeychainError::Mac(_)
    ));
}

#[test]
fn lock_directory_follows_platform_conventions() {
    let env = |pairs: &[(&str, &str)]| {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(v)))
            .collect();
        move |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    };

    assert_eq!(
        resolve_lock_dir("macos", env(&[("HOME", "/Users/alice")])),
        Some(PathBuf::from(
            "/Users/alice/Library/Application Support/moonmail/credential-locks"
        ))
    );
    assert_eq!(
        resolve_lock_dir(
            "linux",
            env(&[("HOME", "/home/alice"), ("XDG_DATA_HOME", "/srv/data")])
        ),
        Some(PathBuf::from("/srv/data/moonmail/credential-locks"))
    );
    assert_eq!(
        resolve_lock_dir(
            "linux",
            env(&[("HOME", "/home/alice"), ("XDG_DATA_HOME", "")])
        ),
        Some(PathBuf::from(
            "/home/alice/.local/share/moonmail/credential-locks"
        ))
    );
    assert_eq!(
        resolve_lock_dir(
            "windows",
            env(&[
                ("LOCALAPPDATA", r"C:\Users\alice\AppData\Local"),
                ("APPDATA", r"C:\Users\alice\AppData\Roaming"),
            ])
        ),
        Some(
            PathBuf::from(r"C:\Users\alice\AppData\Local")
                .join("moonmail")
                .join("credential-locks")
        )
    );
    assert_eq!(
        resolve_lock_dir(
            "windows",
            env(&[("USERPROFILE", r"C:\Users\alice"), ("LOCALAPPDATA", "")])
        ),
        Some(
            PathBuf::from(r"C:\Users\alice")
                .join("AppData")
                .join("Local")
                .join("moonmail")
                .join("credential-locks")
        )
    );
    assert_eq!(resolve_lock_dir("linux", env(&[])), None);
}

#[test]
fn chunking_roundtrips_large_secrets_and_cleans_up_stale_chunks() -> Result {
    use std::{cell::RefCell, collections::BTreeMap};

    #[derive(Default)]
    struct MemRaw(RefCell<BTreeMap<String, Vec<u8>>>);

    impl chunking::RawStore for MemRaw {
        fn read(&self, target: &str) -> std::result::Result<Option<Vec<u8>>, KeychainError> {
            Ok(self.0.borrow().get(target).cloned())
        }
        fn write(&self, target: &str, bytes: &[u8]) -> std::result::Result<(), KeychainError> {
            assert!(
                bytes.len() <= chunking::MAX_CHUNK_BYTES,
                "single blob exceeded safe limit: {}",
                bytes.len()
            );
            self.0
                .borrow_mut()
                .insert(target.to_owned(), bytes.to_vec());
            Ok(())
        }
        fn remove(&self, target: &str) -> std::result::Result<(), KeychainError> {
            self.0.borrow_mut().remove(target);
            Ok(())
        }
    }

    let store = MemRaw::default();
    let base = "dev.moonmail.account:test";
    assert!(chunking::load(&store, base)?.is_none());

    // Small secret fits in one entry.
    let small = SecretString::from("app-password");
    chunking::save(&store, base, &small)?;
    assert_eq!(store.0.borrow().len(), 1);
    assert_eq!(
        chunking::load(&store, base)?
            .ok_or("missing small")?
            .expose_secret(),
        "app-password"
    );

    // Large OAuth record splits cleanly into multiple bounded entries.
    let large_text = "x".repeat(chunking::MAX_CHUNK_BYTES * 2 + 137);
    let large = SecretString::from(large_text.clone());
    chunking::save(&store, base, &large)?;
    assert_eq!(store.0.borrow().len(), 4);
    assert_eq!(
        chunking::load(&store, base)?
            .ok_or("missing large")?
            .expose_secret(),
        large_text
    );

    // Replacing a large record with a small one removes stale chunks.
    chunking::save(&store, base, &small)?;
    assert_eq!(store.0.borrow().len(), 1);
    assert_eq!(
        chunking::load(&store, base)?
            .ok_or("missing shrunk")?
            .expose_secret(),
        "app-password"
    );

    // Deleting a chunked record removes the manifest and every chunk.
    chunking::save(&store, base, &large)?;
    chunking::delete(&store, base)?;
    assert!(store.0.borrow().is_empty());

    // A secret that happens to start with the manifest prefix still round-trips.
    let literal = SecretString::from("moonmail-chunks:v1:not-a-manifest");
    chunking::save(&store, base, &literal)?;
    assert_eq!(
        chunking::load(&store, base)?
            .ok_or("missing literal")?
            .expose_secret(),
        "moonmail-chunks:v1:not-a-manifest"
    );

    // A missing chunk fails cleanly instead of returning truncated data.
    chunking::save(&store, base, &large)?;
    store.0.borrow_mut().remove(&format!("{base}#1"));
    assert!(matches!(
        chunking::load(&store, base),
        Err(KeychainError::CorruptChunk)
    ));
    Ok(())
}
