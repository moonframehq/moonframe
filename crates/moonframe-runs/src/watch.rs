//! Hears that a log changed, from the system: nothing is looked at meanwhile.

use {
    crate::Heard,
    notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _},
    std::{
        path::{Path, PathBuf},
        sync::{Arc, Mutex, PoisonError, mpsc::Sender},
    },
};

/// Watches the agents' folders. For one that is not there yet, as its agent
/// was never run, it watches the nearest folder that is, for the way to it.
pub(crate) struct Watch {
    watcher: RecommendedWatcher,
    roots: Vec<PathBuf>,
    watched: Vec<PathBuf>,
    /// The roots, also as the system spells them: an event may say either.
    spelled: Arc<Mutex<Vec<PathBuf>>>,
}

impl Watch {
    pub(crate) fn new(roots: &[PathBuf], changes: Sender<Heard>) -> Option<Self> {
        let spelled = Arc::new(Mutex::new(roots.to_vec()));
        let of = Arc::clone(&spelled);
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let ours = event.map_or(true, |event| {
                let roots = of.lock().unwrap_or_else(PoisonError::into_inner);
                // Reading the logs is an event too on some systems.
                !matches!(event.kind, EventKind::Access(_)) && concerns(&event.paths, &roots)
            });
            if ours {
                let _ = changes.send(Heard::Changed);
            }
        })
        .inspect_err(|error| tracing::warn!("runs: cannot watch the logs: {error}"))
        .ok()?;
        Some(Self {
            watcher,
            roots: roots.to_vec(),
            watched: Vec::new(),
            spelled,
        })
    }

    /// Watches what of the roots is there by now.
    pub(crate) fn follow(&mut self) {
        for root in self.roots.clone() {
            // A folder made just before its parent was watched is no event:
            // look again until nothing new is there.
            while let Some(near) = root.ancestors().find(|folder| folder.is_dir()) {
                if self.watched.iter().any(|watched| watched == near) {
                    break;
                }
                self.watched.push(near.to_owned());
                self.spell(&root, near);
                let mode = if near == root {
                    RecursiveMode::Recursive
                } else {
                    RecursiveMode::NonRecursive
                };
                if let Err(error) = self.watcher.watch(near, mode) {
                    tracing::warn!("runs: cannot watch {}: {error}", near.display());
                }
            }
        }
    }

    fn spell(&self, root: &Path, near: &Path) {
        let (Ok(real), Ok(rest)) = (near.canonicalize(), root.strip_prefix(near)) else {
            return;
        };
        let spelled = if rest.as_os_str().is_empty() {
            real
        } else {
            real.join(rest)
        };
        let mut roots = self.spelled.lock().unwrap_or_else(PoisonError::into_inner);
        if !roots.contains(&spelled) {
            roots.push(spelled);
        }
    }
}

/// Whether one of `paths` is in a root, or on the way to it. The system may
/// name none, when it lost count.
fn concerns(paths: &[PathBuf], roots: &[PathBuf]) -> bool {
    paths.is_empty()
        || paths.iter().any(|path| {
            roots
                .iter()
                .any(|root| path.starts_with(root) || root.starts_with(path))
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::{
            fs,
            sync::mpsc::{self, Receiver},
            time::Duration,
        },
    };

    fn hears(heard: &Receiver<Heard>) -> bool {
        let once = heard.recv_timeout(Duration::from_secs(10)).is_ok();
        // One write may be more than one event.
        while heard.recv_timeout(Duration::from_millis(500)).is_ok() {}
        once
    }

    #[test]
    fn an_agent_first_run_later_is_heard() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join(".codex/sessions");
        let (changes, heard) = mpsc::channel();
        let mut watch = Watch::new(std::slice::from_ref(&root), changes).unwrap();
        watch.follow();
        fs::create_dir_all(root.join("2026")).unwrap();
        assert!(hears(&heard), "the folder made");
        watch.follow();
        assert!(watch.watched.contains(&root));
        fs::write(root.join("2026/one.jsonl"), "{}").unwrap();
        assert!(hears(&heard), "a log in it");
    }

    #[test]
    fn only_what_leads_to_a_root_counts() {
        let roots = [PathBuf::from("/home/me/.codex/sessions")];
        let one = |path: &str| concerns(&[PathBuf::from(path)], &roots);
        assert!(one("/home/me/.codex") && one("/home/me/.codex/sessions/2026/a.jsonl"));
        assert!(!one("/home/me/.zsh_history") && !one("/home/me/.codex/auth.json"));
    }
}
