//! Hearing at once that a launcher was started again, which shows or hides
//! it: other apps look for that a few times a second, too late here.

use {
    crate::panes::POLL,
    futures::{
        FutureExt as _, StreamExt as _,
        channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded},
        select_biased,
    },
    gpui_kit::AsyncApp,
    notify::{RecommendedWatcher, RecursiveMode, Watcher as _},
    std::{
        path::{Path, PathBuf},
        sync::{Arc, OnceLock},
    },
};

/// What wakes the app to read its inbox.
#[derive(Default)]
pub(crate) struct Again {
    /// None once nothing watches: the inbox is then looked at now and then.
    changes: Option<UnboundedReceiver<()>>,
    /// Watches for as long as this is here, from when its thread set it up.
    _watcher: Arc<OnceLock<RecommendedWatcher>>,
}

impl Again {
    /// Watches `inbox` when the app is a launcher; it is looked at now and
    /// then all the same. A thread sets that up, as the disk may be slow.
    pub(crate) fn new(inbox: &Path) -> Self {
        if !super::on() || cfg!(test) {
            return Self::default();
        }
        Self::watching(inbox.to_owned())
    }

    fn watching(inbox: PathBuf) -> Self {
        let (sender, changes) = unbounded();
        let watcher = Arc::new(OnceLock::new());
        let set = watcher.clone();
        std::thread::spawn(move || match watch(&inbox, sender) {
            Ok(watcher) => drop(set.set(watcher)),
            Err(error) => tracing::warn!("launcher: cannot watch its inbox: {error}"),
        });
        Self {
            changes: Some(changes),
            _watcher: watcher,
        }
    }

    /// Waits until the inbox is worth reading.
    pub(crate) async fn wait(&mut self, cx: &AsyncApp) {
        let mut later = cx.background_executor().timer(POLL).fuse();
        let Some(changes) = &mut self.changes else {
            later.await;
            return;
        };
        let ended = select_biased! {
            change = changes.next() => change.is_none(),
            () = later => false,
        };
        if ended {
            // It cannot be watched, and would say so at once each time.
            self.changes = None;
            later.await;
        }
    }
}

fn watch(inbox: &Path, sender: UnboundedSender<()>) -> notify::Result<RecommendedWatcher> {
    std::fs::create_dir_all(inbox)?;
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let left = event.is_ok_and(|event| {
            !event.kind.is_access()
                && event
                    .paths
                    .iter()
                    .any(|path| path.extension().is_some_and(|kind| kind == "json"))
        });
        if left {
            let _ = sender.unbounded_send(());
        }
    })?;
    watcher.watch(inbox, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, futures::executor::block_on, std::time::Duration};

    #[test]
    fn a_message_left_is_heard() {
        let root = tempfile::tempdir().unwrap();
        let inbox = root.path().join("made/inbox");
        let mut again = Again::watching(inbox.clone());
        let mut changes = again.changes.take().unwrap();
        // Its thread is setting up: messages are left until one is heard.
        let heard = (0..400).any(|at| {
            std::thread::sleep(Duration::from_millis(25));
            let _ = std::fs::write(inbox.join(format!("{at}.json")), "{}");
            changes.next().now_or_never().flatten().is_some()
        });
        assert!(heard);
    }

    #[test]
    fn an_inbox_that_cannot_be_watched_ends_the_wait() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("file");
        std::fs::write(&file, "").unwrap();
        let mut again = Again::watching(file.join("inbox"));
        assert_eq!(block_on(again.changes.as_mut().unwrap().next()), None);
    }
}
