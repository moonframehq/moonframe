//! Tells the other running copies of an app that something they share on disk
//! changed. Each copy has a [`Bell`] on one folder, and a file of its own
//! there, which it writes to ring. The others hear it from the system, so a
//! copy nobody rings for does nothing at all.
//!
//! A ring says only that there is news: whoever hears it looks for itself.

use {
    notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _},
    std::{
        ffi::{OsStr, OsString},
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    },
};

/// Counts the bells of this process, and the rings: a file written with what
/// it held might be no change.
static COUNT: AtomicU64 = AtomicU64::new(0);

/// One copy's place in the folder.
pub struct Bell {
    folder: PathBuf,
    /// This copy's file, which it does not hear itself.
    name: OsString,
    rung: bool,
    watcher: Option<RecommendedWatcher>,
}

impl Bell {
    /// A bell on `folder`, which holds nothing else. Nothing is made there
    /// before it rings or listens.
    pub fn new(folder: PathBuf) -> Self {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        Self {
            folder,
            name: format!("{}-{count}", std::process::id()).into(),
            rung: false,
            watcher: None,
        }
    }

    /// Rings for the other copies.
    pub fn ring(&mut self) {
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let file = self.folder.join(&self.name);
        let rung =
            fs::create_dir_all(&self.folder).and_then(|()| fs::write(file, count.to_string()));
        match rung {
            Ok(()) => self.rung = true,
            Err(error) => tracing::warn!("cannot tell other copies of the app: {error}"),
        }
    }

    /// Runs `heard` on a thread of the system's watcher as another copy rings,
    /// maybe more than once for a ring. What changed before this returns is
    /// not told: look for it after. Asked again, it does nothing.
    pub fn listen(&mut self, heard: impl Fn() + Send + 'static) {
        let own = self.name.clone();
        self.listen_to(move |name| name != own, heard);
    }

    /// As [`Bell::listen`], but hears no bell of this process: for one that
    /// learns what happens here in another way.
    pub fn listen_outside(&mut self, heard: impl Fn() + Send + 'static) {
        let here = format!("{}-", std::process::id());
        self.listen_to(
            move |name| !name.to_string_lossy().starts_with(&here),
            heard,
        );
    }

    fn listen_to(
        &mut self,
        other: impl Fn(&OsStr) -> bool + Send + 'static,
        heard: impl Fn() + Send + 'static,
    ) {
        if self.watcher.is_some() {
            return;
        }
        // The folder being made is told of late, and is no ring.
        let folder = self.folder.file_name().map(OsStr::to_owned);
        let other = move |name: &OsStr| Some(name) != folder.as_deref() && other(name);
        let watcher = fs::create_dir_all(&self.folder)
            .map_err(notify::Error::io)
            .and_then(|()| {
                let mut watcher =
                    notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                        // An error may be events that were lost.
                        if event.map_or(true, |event| from_another(&event, &other)) {
                            heard();
                        }
                    })?;
                watcher.watch(&self.folder, RecursiveMode::NonRecursive)?;
                Ok(watcher)
            });
        match watcher {
            Ok(watcher) => {
                self.watcher = Some(watcher);
                self.sweep();
            },
            Err(error) => tracing::warn!("cannot hear other copies of the app: {error}"),
        }
    }

    /// Takes away what copies that crashed left. One that runs makes its file
    /// again as it rings.
    fn sweep(&self) {
        let Ok(files) = fs::read_dir(&self.folder) else {
            return;
        };
        for file in files.flatten().filter(|file| file.file_name() != self.name) {
            let _ = fs::remove_file(file.path());
        }
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        if self.rung {
            let _ = fs::remove_file(self.folder.join(&self.name));
        }
    }
}

/// Whether `event` is of a file that is an `other`'s, or says that some were
/// lost.
fn from_another(event: &notify::Event, other: &impl Fn(&OsStr) -> bool) -> bool {
    // Reading is an event too on some systems.
    !matches!(event.kind, EventKind::Access(_))
        && (event.need_rescan()
            || event
                .paths
                .iter()
                .any(|path| path.file_name().is_none_or(other)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::{sync::mpsc, time::Duration},
    };

    const LONG: Duration = Duration::from_secs(20);
    /// Long after a ring is heard.
    const QUIET: Duration = Duration::from_millis(700);

    #[test]
    fn the_others_hear_each_ring_and_who_rings_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("a.bell");
        let (mut one, mut two) = (Bell::new(folder.clone()), Bell::new(folder.clone()));
        assert!(!folder.exists());
        let hears = |bell: &mut Bell| {
            let (tell, told) = mpsc::channel();
            bell.listen(move || {
                let _ = tell.send(());
            });
            told
        };
        let (at_one, at_two) = (hears(&mut one), hears(&mut two));
        for told in [&at_one, &at_two] {
            assert!(told.recv_timeout(QUIET).is_err(), "nobody rang");
        }
        for _ in 0..3 {
            one.ring();
            at_two.recv_timeout(LONG).unwrap();
            while at_two.recv_timeout(QUIET).is_ok() {}
        }
        assert!(at_one.try_recv().is_err(), "it heard itself");

        drop((one, two));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    }

    #[test]
    fn one_that_listens_outside_hears_only_other_processes() {
        let dir = tempfile::tempdir().unwrap();
        let (mut here, mut bell) = (
            Bell::new(dir.path().to_owned()),
            Bell::new(dir.path().to_owned()),
        );
        let (tell, told) = mpsc::channel();
        bell.listen_outside(move || {
            let _ = tell.send(());
        });
        while told.recv_timeout(QUIET).is_ok() {}
        here.ring();
        assert!(told.recv_timeout(QUIET).is_err(), "it heard its process");
        // No process has this number.
        fs::write(dir.path().join("0-0"), "1").unwrap();
        told.recv_timeout(LONG).unwrap();
    }

    #[test]
    fn what_a_crashed_copy_left_goes() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("1-0"), "").unwrap();
        let mut bell = Bell::new(dir.path().to_owned());
        bell.ring();
        bell.listen(|| {});
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
