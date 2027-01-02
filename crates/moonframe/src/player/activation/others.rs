//! The system's own events, by `notify`, whose thread sleeps until one comes.

use {
    notify::{RecommendedWatcher, RecursiveMode, Watcher as _},
    std::{path::Path, sync::mpsc},
};

/// Ends the wait when dropped.
pub(super) struct Stop(#[allow(dead_code, reason = "held for its drop")] RecommendedWatcher);

pub(super) struct Changes(mpsc::Receiver<()>);

/// What changes in `folder` from now on.
pub(super) fn of(folder: &Path) -> notify::Result<(Stop, Changes)> {
    let (sender, changes) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // Reading the folder is an event too on Linux. An error may hide a
        // request, so it is a reason to look.
        if event.is_ok_and(|event| event.kind.is_access()) {
            return;
        }
        let _ = sender.send(());
    })?;
    watcher.watch(folder, RecursiveMode::NonRecursive)?;
    Ok((Stop(watcher), Changes(changes)))
}

impl Changes {
    /// Sleeps until something changed; false once nobody listens.
    pub(super) fn wait(&self) -> bool {
        // The watcher has the only sender.
        if self.0.recv().is_err() {
            return false;
        }
        while self.0.try_recv().is_ok() {}
        true
    }
}
