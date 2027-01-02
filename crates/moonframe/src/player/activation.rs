//! Hearing of second launches as they come, with nothing that looks for them
//! while none do: the system tells of a request left in the folder, and a
//! thread that sleeps until then reads it.

#[cfg_attr(target_os = "macos", path = "activation/macos.rs")]
#[cfg_attr(not(target_os = "macos"), path = "activation/others.rs")]
mod changes;

use {
    crate::panes,
    changes::Stop,
    std::{path::Path, sync::Arc, thread},
};

/// Told once for every launch, or several at the same time.
pub(super) type Woken = Arc<dyn Fn() + Send + Sync>;

/// Hears requests until dropped.
pub(super) struct Listener {
    _stop: Stop,
    #[cfg(test)]
    reads: Arc<std::sync::atomic::AtomicUsize>,
}

/// Calls `woken`, on a thread, for the requests in `folder` now and later.
pub(super) fn listen(folder: &Path, woken: Woken) -> Result<Listener, String> {
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    // Before the first look, so a request left in between is not missed.
    let (stop, changes) = changes::of(folder).map_err(|error| error.to_string())?;
    #[cfg(test)]
    let reads = Arc::<std::sync::atomic::AtomicUsize>::default();
    let hearing = {
        let folder = folder.to_owned();
        #[cfg(test)]
        let reads = reads.clone();
        move || {
            loop {
                #[cfg(test)]
                reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if !panes::take(&folder).is_empty() {
                    woken();
                }
                if !changes.wait() {
                    return;
                }
            }
        }
    };
    thread::Builder::new()
        .name("launches".to_owned())
        .spawn(hearing)
        .map_err(|error| error.to_string())?;
    Ok(Listener {
        _stop: stop,
        #[cfg(test)]
        reads,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::panes::Request,
        std::{
            sync::{Mutex, atomic::Ordering, mpsc},
            time::{Duration, Instant},
        },
    };

    const PATIENCE: Duration = Duration::from_secs(5);

    fn listening(folder: &Path) -> (Listener, mpsc::Receiver<()>) {
        let (sender, heard) = mpsc::channel();
        let sender = Mutex::new(sender);
        let woken = Arc::new(move || sender.lock().unwrap().send(()).unwrap_or_default());
        (listen(folder, woken).unwrap(), heard)
    }

    fn launch(folder: &Path) {
        panes::leave(folder, &Request::forward(Vec::new())).unwrap();
    }

    #[test]
    fn requests_from_before_and_after_it_listens_are_heard() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("made/open");
        // Left together while the app starts: one wake.
        launch(&folder);
        launch(&folder);
        let (_listener, heard) = listening(&folder);
        heard.recv_timeout(PATIENCE).unwrap();
        assert!(heard.try_recv().is_err());
        launch(&folder);
        heard.recv_timeout(PATIENCE).unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }

    #[test]
    fn the_folder_is_not_read_while_nothing_comes() {
        let dir = tempfile::tempdir().unwrap();
        let (listener, heard) = listening(dir.path());
        launch(dir.path());
        heard.recv_timeout(PATIENCE).unwrap();
        // The events of taking that request settle first.
        let reads = || listener.reads.load(Ordering::SeqCst);
        let (mut last, started) = (reads(), Instant::now());
        let mut since = Instant::now();
        while since.elapsed() < Duration::from_millis(1500) {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "it never rests"
            );
            thread::sleep(Duration::from_millis(50));
            if reads() != last {
                (last, since) = (reads(), Instant::now());
            }
        }
        assert!(last < 10, "{last} reads for one request");
    }

    #[test]
    fn a_folder_that_cannot_be_watched_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(listen(&file.join("open"), Arc::new(|| {})).is_err());
    }
}
