//! Hears from the system that the user's list of packages changed: nothing is
//! looked at meanwhile.

use {
    notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _},
    std::{ffi::OsStr, fs, path::Path},
};

/// Calls back until it is dropped.
pub(crate) struct Watch {
    _watcher: RecommendedWatcher,
}

impl Watch {
    /// Watches the packages of the folder `user`, made if it is not there.
    pub(crate) fn new(user: &Path, changed: impl Fn() + Send + 'static) -> Option<Self> {
        let list = OsStr::new(moonframe_packages::packages::FILE);
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                // An error may be a change that was missed.
                let ours = event.map_or(true, |event| {
                    let named = event
                        .paths
                        .iter()
                        .any(|path| path.file_name() == Some(list));
                    !matches!(event.kind, EventKind::Access(_)) && (named || event.need_rescan())
                });
                if ours {
                    changed();
                }
            });
        let watched = fs::create_dir_all(user)
            .map_err(notify::Error::io)
            .and_then(|()| {
                watcher
                    .as_mut()
                    .map_err(|error| notify::Error::generic(&error.to_string()))?
                    .watch(user, RecursiveMode::NonRecursive)
            });
        if let Err(error) = watched {
            tracing::warn!("{}: cannot watch the packages: {error}", user.display());
            return None;
        }
        Some(Self {
            _watcher: watcher.ok()?,
        })
    }
}
