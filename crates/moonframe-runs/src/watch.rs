//! Hears that a log changed, from the system: nothing is looked at meanwhile.

use {
    crate::Heard,
    notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _},
    std::{path::PathBuf, sync::mpsc::Sender},
};

pub(crate) fn watch(roots: &[PathBuf], changes: Sender<Heard>) -> Option<RecommendedWatcher> {
    let made = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // Reading the logs is an event too on some systems.
        let read = event.is_ok_and(|event| matches!(event.kind, EventKind::Access(_)));
        if !read {
            let _ = changes.send(Heard::Changed);
        }
    });
    let mut watcher = made
        .inspect_err(|error| tracing::warn!("runs: cannot watch the logs: {error}"))
        .ok()?;
    for root in roots.iter().filter(|root| root.is_dir()) {
        if let Err(error) = watcher.watch(root, RecursiveMode::Recursive) {
            tracing::warn!("runs: cannot watch {}: {error}", root.display());
        }
    }
    Some(watcher)
}
