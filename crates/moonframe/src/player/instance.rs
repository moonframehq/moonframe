//! One process for each app's records. Unlike `crate::instance`, a lock that
//! cannot be taken stops the launch: two writers could each undo the other's
//! edits.

use {
    super::{
        Problem,
        activation::{self, Listener},
    },
    crate::panes::{self, Request},
    std::{
        fs::{File, OpenOptions, TryLockError},
        io,
        path::{Path, PathBuf},
        sync::{Arc, Mutex, PoisonError},
        time::{Duration, Instant},
    },
};

/// How long a second launch waits for the running one to answer.
const ANSWERS: Duration = Duration::from_secs(10);
/// How often it looks; it has nothing else to do, and then ends.
const LOOKS: Duration = Duration::from_millis(50);

/// Where one app keeps its records and what goes with them, side by side.
#[derive(Clone, Debug)]
pub struct Place {
    folder: PathBuf,
    profile: String,
}

impl Place {
    /// Where the app of `profile` keeps its own, as every profile does.
    pub fn own(profile: &str) -> Result<Self, Problem> {
        // Without a home the usual folder is a new one each time.
        let home = moonframe_providers::program::home().is_some()
            || std::env::var_os("XDG_STATE_HOME").is_some_and(|dir| Path::new(&dir).is_absolute());
        if !home {
            return Err(Problem::new(
                "Your home folder cannot be found, so nothing you enter could be kept.",
            ));
        }
        Ok(Self::within(crate::paths::state_dir(), profile))
    }

    /// Everything in `folder` instead: a preview, or a check.
    pub fn within(folder: impl Into<PathBuf>, profile: &str) -> Self {
        Self {
            folder: folder.into(),
            profile: profile.to_owned(),
        }
    }

    /// The database of records.
    pub fn store(&self) -> PathBuf {
        self.folder.join(format!("state-{}.sqlite", self.profile))
    }

    /// Where the window was.
    pub(super) fn window(&self) -> PathBuf {
        self.folder.join(format!("window-{}.json", self.profile))
    }

    fn lock(&self) -> PathBuf {
        self.folder.join(format!("{}.lock", self.profile))
    }

    /// Where second launches leave their requests.
    pub(super) fn requests(&self) -> PathBuf {
        self.folder.join(format!("{}.open", self.profile))
    }
}

/// The lock this process holds until it ends, and its ear for second launches.
pub(super) struct Instance {
    _lock: File,
    requests: PathBuf,
    woken: activation::Woken,
    listener: Mutex<Result<Listener, String>>,
}

impl Instance {
    /// Takes the lock of `place`, or asks the app that has it to come forward
    /// and returns `None`. Waits for the disk: not for the UI thread.
    pub(super) fn claim(
        place: &Place,
        woken: activation::Woken,
    ) -> Result<Option<Arc<Self>>, Problem> {
        let cannot = |error: io::Error| {
            Problem::new(format!(
                "It cannot make sure that it runs only once, which keeps your records safe: {} \
                 ({error}).",
                place.lock().display()
            ))
        };
        let lock = match take(&place.lock()).map_err(cannot)? {
            Some(lock) => lock,
            None => match hand_over(place, ANSWERS).map_err(cannot)? {
                Answer::Came => return Ok(None),
                Answer::Left(lock) => lock,
                Answer::Silent => {
                    return Err(Problem::new(
                        "It is open already, but does not answer. Quit it, then open it again.",
                    ));
                },
            },
        };
        let requests = place.requests();
        let listener = activation::listen(&requests, woken.clone());
        Ok(Some(Arc::new(Self {
            _lock: lock,
            requests,
            woken,
            listener: Mutex::new(listener),
        })))
    }

    /// Why second launches are not heard, if so.
    pub(super) fn deaf(&self) -> Option<String> {
        let listener = self.listener.lock();
        let listener = listener.unwrap_or_else(PoisonError::into_inner);
        listener.as_ref().err().cloned()
    }

    /// Tries to hear them again; why not, if it cannot. Waits for the disk.
    pub(super) fn listen_again(&self) -> Option<String> {
        let listener = activation::listen(&self.requests, self.woken.clone());
        *(self.listener.lock()).unwrap_or_else(PoisonError::into_inner) = listener;
        self.deaf()
    }

    /// Takes no more requests: one left now waits for the lock instead.
    pub(super) fn leave(&self) {
        *(self.listener.lock()).unwrap_or_else(PoisonError::into_inner) = Err("leaving".to_owned());
    }
}

/// The lock at `path`, or `None` when another process holds it.
fn take(path: &Path) -> io::Result<Option<File>> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// What became of asking the running app to come forward.
enum Answer {
    Came,
    /// It was quitting: this launch has the lock now.
    Left(File),
    Silent,
}

fn hand_over(place: &Place, patience: Duration) -> io::Result<Answer> {
    let request = panes::leave(&place.requests(), &Request::forward(Vec::new()))?;
    let asked = Instant::now();
    loop {
        if !request.try_exists()? {
            return Ok(Answer::Came);
        }
        let lock = take(&place.lock())?;
        if lock.is_some() || asked.elapsed() > patience {
            let _ = std::fs::remove_file(&request);
            return Ok(lock.map_or(Answer::Silent, Answer::Left));
        }
        std::thread::sleep(LOOKS);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::sync::mpsc};

    fn place() -> (tempfile::TempDir, Place) {
        let dir = tempfile::tempdir().unwrap();
        let place = Place::within(dir.path(), "player-1");
        (dir, place)
    }

    fn woken() -> (activation::Woken, mpsc::Receiver<()>) {
        let (sender, heard) = mpsc::channel();
        let sender = Mutex::new(sender);
        let woken = Arc::new(move || sender.lock().unwrap().send(()).unwrap_or_default());
        (woken, heard)
    }

    #[test]
    fn launched_twice_one_runs_and_hears_of_the_other() {
        let (_dir, place) = place();
        let (first, heard) = woken();
        let first = Instance::claim(&place, first).unwrap().unwrap();
        assert_eq!(first.deaf(), None);
        // At once: several launches while the first still starts.
        std::thread::scope(|scope| {
            for at in 0..3 {
                let place = &place;
                scope.spawn(move || {
                    // Requests are told apart by process, which these share.
                    std::thread::sleep(Duration::from_millis(at));
                    assert!(Instance::claim(place, woken().0).unwrap().is_none());
                });
            }
        });
        heard.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(std::fs::read_dir(place.requests()).unwrap().count(), 0);
    }

    #[test]
    fn a_launch_while_the_app_quits_takes_its_place() {
        let (_dir, place) = place();
        let first = Instance::claim(&place, woken().0).unwrap().unwrap();
        first.leave();
        std::thread::scope(|scope| {
            let second = scope.spawn(|| Instance::claim(&place, woken().0).unwrap());
            std::thread::sleep(Duration::from_millis(200));
            drop(first);
            assert!(second.join().unwrap().is_some());
        });
        assert_eq!(std::fs::read_dir(place.requests()).unwrap().count(), 0);
    }

    #[test]
    fn an_app_that_does_not_answer_is_not_joined() {
        let (_dir, place) = place();
        let _held = take(&place.lock()).unwrap().unwrap();
        let answer = hand_over(&place, Duration::from_millis(120)).unwrap();
        assert!(matches!(answer, Answer::Silent));
        assert_eq!(std::fs::read_dir(place.requests()).unwrap().count(), 0);
    }

    #[test]
    fn a_lock_that_cannot_be_made_is_no_reason_to_run_without() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        let place = Place::within(file.join("state"), "player-1");
        assert!(Instance::claim(&place, woken().0).is_err());
    }

    #[test]
    fn two_apps_run_beside_each_other() {
        let (dir, place) = place();
        let _first = Instance::claim(&place, woken().0).unwrap().unwrap();
        let other = Place::within(dir.path(), "player-2");
        assert!(Instance::claim(&other, woken().0).unwrap().is_some());
        assert_ne!(place.store(), other.store());
    }

    #[test]
    fn an_app_that_cannot_hear_says_so_and_can_try_again() {
        let (_dir, place) = place();
        std::fs::write(place.requests(), "in the way").unwrap();
        let app = Instance::claim(&place, woken().0).unwrap().unwrap();
        assert!(app.deaf().is_some());
        assert!(app.listen_again().is_some());
        std::fs::remove_file(place.requests()).unwrap();
        assert_eq!(app.listen_again(), None);
    }
}
