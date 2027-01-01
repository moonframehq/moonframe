//! Coalesce bursts of transcript writes. No timer runs between changes.
use {
    crate::{
        Heard, Question,
        apps::{App, Root},
    },
    moonframe_core::Data,
    moonframe_providers::{Handle, Origin},
    notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher},
    std::{
        collections::BTreeSet,
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, Sender},
        },
        thread,
        time::Duration,
    },
};

pub(super) fn start(roots: &[Root], inbox: Sender<Heard>) -> Option<RecommendedWatcher> {
    let (changed, events) = mpsc::sync_channel(1);
    // Watch the nearest existing parent until an agent creates its first
    // session directory. Never watch the entire home tree recursively.
    let dirs: Vec<_> = roots
        .iter()
        .filter_map(|root| {
            if root.app == App::OpenCode {
                Some((root.dir.parent()?.to_owned(), RecursiveMode::NonRecursive))
            } else {
                Some((root.dir.clone(), RecursiveMode::Recursive))
            }
        })
        .collect();
    let paths = dirs.clone();
    let rebuild = Arc::new(AtomicBool::new(false));
    let topology = Arc::clone(&rebuild);
    let mut watcher = RecommendedWatcher::new(
        move |event| {
            let Some(rebuild) = change(event, &paths) else {
                return;
            };
            if rebuild {
                topology.store(true, Ordering::Relaxed);
            }
            let _ = changed.try_send(());
        },
        notify::Config::default().with_follow_symlinks(false),
    )
    .ok()?;
    for (dir, mode) in dirs {
        if let Some(parent) = dir.ancestors().find(|path| path.is_dir()) {
            let mode = if parent == dir {
                mode
            } else {
                RecursiveMode::NonRecursive
            };
            if let Err(error) = watcher.watch(parent, mode) {
                tracing::warn!(%error, "could not watch agent chats");
            }
        }
    }
    thread::Builder::new()
        .name("past-watch".into())
        .spawn(move || {
            while events.recv().is_ok() {
                thread::sleep(Duration::from_millis(500));
                if matches!(events.try_recv(), Err(mpsc::TryRecvError::Disconnected)) {
                    return;
                }
                if inbox
                    .send(Heard::Changed(rebuild.swap(false, Ordering::Relaxed)))
                    .is_err()
                {
                    break;
                }
            }
        })
        .ok()?;
    Some(watcher)
}

/// None for unrelated writes, true when the watched paths may have changed.
fn change(
    event: notify::Result<notify::Event>,
    paths: &[(PathBuf, RecursiveMode)],
) -> Option<bool> {
    let Ok(event) = event else {
        return Some(true);
    };
    if event.need_rescan() {
        return Some(true);
    }
    let vanished = match event.kind {
        EventKind::Remove(_) | EventKind::Modify(notify::event::ModifyKind::Name(_)) => true,
        EventKind::Create(_) | EventKind::Modify(_) => false,
        _ => return None,
    };
    if event
        .paths
        .iter()
        .any(|path| paths.iter().any(|(dir, _)| dir.starts_with(path)))
    {
        return Some(true);
    }
    event
        .paths
        .iter()
        .any(|path| {
            paths.iter().any(|(dir, mode)| match mode {
                RecursiveMode::NonRecursive => {
                    path.parent() == Some(dir.as_path())
                        && matches!(
                            path.file_name().and_then(|s| s.to_str()),
                            Some("opencode.db" | "opencode.db-wal")
                        )
                },
                RecursiveMode::Recursive => {
                    path.starts_with(dir)
                        && (vanished
                            || matches!(
                                path.extension().and_then(|s| s.to_str()),
                                Some("json" | "jsonl")
                            )
                            || path.is_dir())
                },
            })
        })
        .then_some(false)
}

// Only questions accepted by Past::receive reach this set. One notification
// consumes a subscription. A visible component renews it with its next query.
#[derive(Default)]
pub(super) struct Listeners {
    chats: BTreeSet<(Origin, String)>,
    hosts: BTreeSet<(Origin, String)>,
}

impl Listeners {
    pub(super) fn register(&mut self, question: &Question) {
        let waiting = match question.action() {
            Some("find") => &mut self.chats,
            Some("hosts") => &mut self.hosts,
            _ => return,
        };
        let key = (question.origin, question.from.clone());
        if question.message["watch"] == true {
            waiting.insert(key);
        } else {
            waiting.remove(&key);
        }
    }

    pub(super) fn watching(&self) -> bool {
        !self.chats.is_empty()
    }

    pub(super) fn chats(&mut self, host: &Handle) {
        for (origin, to) in std::mem::take(&mut self.chats) {
            host.send_to_origin(origin, &to, "past-changed".into());
        }
    }

    pub(super) fn hosts(&mut self, host: &Handle) {
        for (origin, to) in std::mem::take(&mut self.hosts) {
            host.send_to_origin(origin, &to, Data::map([("refresh", true.into())]));
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        notify::{
            Event,
            event::{Flag, ModifyKind, RemoveKind, RenameMode},
        },
    };

    #[test]
    fn vanished_directories_and_lost_events_refresh() {
        let roots = [(PathBuf::from("/sessions"), RecursiveMode::Recursive)];
        for kind in [
            EventKind::Remove(RemoveKind::Folder),
            EventKind::Modify(ModifyKind::Name(RenameMode::From)),
        ] {
            let event = Event::new(kind).add_path("/sessions/missing".into());
            assert_eq!(change(Ok(event), &roots), Some(false));
        }
        let rescan = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        assert_eq!(change(Ok(rescan), &roots), Some(true));
        assert_eq!(
            change(Err(notify::Error::generic("lost")), &roots),
            Some(true)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linked_folders_outside_the_tree_are_not_watched() -> std::io::Result<()> {
        let root = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        std::os::unix::fs::symlink(outside.path(), root.path().join("linked"))?;
        let (tx, rx) = mpsc::channel();
        let _watch = start(
            &[Root {
                app: App::Claude,
                dir: root.path().into(),
                host: None,
            }],
            tx,
        )
        .ok_or_else(|| std::io::Error::other("no watcher"))?;
        std::fs::write(outside.path().join("chat.jsonl"), "outside")?;
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(3)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        std::fs::write(root.path().join("chat.jsonl"), "inside")?;
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(5)),
            Ok(Heard::Changed(_))
        ));
        Ok(())
    }
}
