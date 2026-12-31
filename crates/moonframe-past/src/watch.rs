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
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else {
            return;
        };
        if !matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
        ) {
            return;
        }
        for path in event.paths {
            if paths.iter().any(|(dir, _)| dir.starts_with(&path)) {
                topology.store(true, Ordering::Relaxed);
            } else if !paths.iter().any(|(dir, mode)| {
                if *mode == RecursiveMode::NonRecursive {
                    path.parent() == Some(dir.as_path())
                        && matches!(
                            path.file_name().and_then(|s| s.to_str()),
                            Some("opencode.db" | "opencode.db-wal")
                        )
                } else {
                    path.starts_with(dir)
                        && (matches!(
                            path.extension().and_then(|s| s.to_str()),
                            Some("json" | "jsonl")
                        ) || path.is_dir())
                }
            }) {
                continue;
            }
            let _ = changed.try_send(());
        }
    })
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
                thread::sleep(Duration::from_secs(2));
                let _ = events.try_recv();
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

    pub(super) fn chats(&mut self, host: &Handle) {
        for (origin, to) in std::mem::take(&mut self.chats) {
            host.send_to_origin(origin, &to, "again".into());
        }
    }

    pub(super) fn hosts(&mut self, host: &Handle) {
        for (origin, to) in std::mem::take(&mut self.hosts) {
            host.send_to_origin(origin, &to, Data::map([("refresh", true.into())]));
        }
    }
}
