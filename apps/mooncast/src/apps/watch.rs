//! Says when the folders apps are installed in change, so a new app is found
//! at once rather than at the next look.

use {
    moonframe::Handle,
    notify::{RecommendedWatcher, RecursiveMode, Watcher as _},
    std::{
        collections::HashSet,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
    },
};

#[derive(Default)]
pub(crate) struct Watch {
    watcher: Option<RecommendedWatcher>,
    watched: HashSet<PathBuf>,
    /// The folders apps are installed in, there or not.
    wanted: Arc<Mutex<Vec<PathBuf>>>,
    changed: Arc<AtomicBool>,
}

impl Watch {
    /// Follows `folders`. The folder above one that is not there yet is
    /// followed instead, which says when it is made; then this is called again.
    pub(crate) fn follow(&mut self, folders: Vec<PathBuf>, host: &Handle) {
        if self.watcher.is_none() {
            let (changed, wanted) = (Arc::clone(&self.changed), Arc::clone(&self.wanted));
            let host = host.clone();
            self.watcher = notify::recommended_watcher(move |event: notify::Result<_>| {
                let wanted = wanted.lock().unwrap_or_else(PoisonError::into_inner);
                if event.is_ok_and(|event: notify::Event| matters(&event, &wanted)) {
                    changed.store(true, Ordering::Relaxed);
                    host.wake();
                }
            })
            .inspect_err(|error| tracing::warn!("cannot watch for new apps: {error}"))
            .ok();
        }
        let Some(watcher) = &mut self.watcher else {
            return;
        };
        // As the system names them in what it says.
        folders
            .iter()
            .map(|folder| folder.canonicalize().unwrap_or_else(|_| folder.clone()))
            .chain(folders.iter().cloned())
            .collect::<Vec<_>>()
            .clone_into(&mut self.wanted.lock().unwrap_or_else(PoisonError::into_inner));
        // One made again is followed again.
        self.watched.retain(|folder| folder.is_dir());
        for folder in folders {
            let (folder, how) = if folder.is_dir() {
                (folder, RecursiveMode::Recursive)
            } else {
                match folder.parent().filter(|above| above.is_dir()) {
                    Some(above) => (above.to_owned(), RecursiveMode::NonRecursive),
                    None => continue,
                }
            };
            if self.watched.contains(&folder) {
                continue;
            }
            match watcher.watch(&folder, how) {
                Ok(()) => {
                    self.watched.insert(folder);
                },
                Err(error) => tracing::warn!("cannot watch {}: {error}", folder.display()),
            }
        }
    }

    /// Whether anything changed since the last call.
    pub(crate) fn changed(&self) -> bool {
        self.changed.swap(false, Ordering::Relaxed)
    }
}

fn matters(event: &notify::Event, wanted: &[PathBuf]) -> bool {
    !event.kind.is_access()
        && event.paths.iter().any(|path| {
            !inside_an_app(path) && wanted.iter().any(|folder| path.starts_with(folder))
        })
}

/// Whether `path` is within a macOS app, whose own files come and go as it
/// runs and updates. An update also replaces the app itself, which is seen.
fn inside_an_app(path: &Path) -> bool {
    path.ancestors()
        .skip(1)
        .any(|folder| folder.extension().is_some_and(|kind| kind == "app"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_folders_of_apps_matter() {
        let made = |path: &str| {
            notify::Event::new(notify::EventKind::Create(notify::event::CreateKind::Any))
                .add_path(PathBuf::from(path))
        };
        let wanted = [PathBuf::from("/home/a/applications")];
        assert!(matters(&made("/home/a/applications"), &wanted));
        assert!(matters(&made("/home/a/applications/b.desktop"), &wanted));
        assert!(!matters(&made("/home/a/other"), &wanted));
    }

    #[test]
    fn an_apps_own_files_do_not_matter() {
        assert!(inside_an_app(Path::new("/Applications/A.app/Contents/x")));
        assert!(!inside_an_app(Path::new("/Applications/A.app")));
        assert!(!inside_an_app(Path::new(
            "/usr/share/applications/a.desktop"
        )));
    }
}
