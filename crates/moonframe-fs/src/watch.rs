//! Non-recursive OS notifications. Coalesce bursts before waking the coordinator.
use {
    crate::workers::Event,
    notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _},
    std::{
        collections::BTreeSet,
        path::PathBuf,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc::Sender,
        },
    },
};

pub(super) struct DirWatcher {
    watcher: RecommendedWatcher,
    pending: Arc<AtomicBool>,
    missed: Arc<AtomicBool>,
    watched: BTreeSet<PathBuf>,
}

/// Whether to read the folders again. A full kernel queue arrives as a rescan
/// request or an error, not as a file event, and records a loss.
fn notice(event: &notify::Result<notify::Event>, lost: &AtomicBool) -> bool {
    let Ok(event) = event else {
        lost.store(true, Ordering::Release);
        return true;
    };
    if event.need_rescan() {
        lost.store(true, Ordering::Release);
        return true;
    }
    matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) | EventKind::Any
    )
}

impl DirWatcher {
    pub fn new(events: Sender<Event>) -> notify::Result<Self> {
        let pending = Arc::new(AtomicBool::new(false));
        let missed = Arc::new(AtomicBool::new(false));
        let (flag, lost) = (pending.clone(), missed.clone());
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if notice(&event, &lost) && !flag.swap(true, Ordering::AcqRel) {
                let _ = events.send(Event::Changed);
            }
        })?;
        Ok(Self {
            watcher,
            pending,
            missed,
            watched: BTreeSet::new(),
        })
    }

    /// Allow the next wake-up. Returns whether the system lost events since
    /// the last one, so that the listing may have changed in any way.
    pub fn acknowledge(&self) -> bool {
        self.pending.store(false, Ordering::Release);
        self.missed.swap(false, Ordering::AcqRel)
    }

    /// As if the system had dropped events.
    #[cfg(all(test, feature = "desktop", unix))]
    pub fn lose(&self) {
        self.missed.store(true, Ordering::Release);
    }

    pub fn set_paths(&mut self, paths: &[PathBuf]) {
        self.watched.retain(|old| {
            if paths.contains(old) {
                return true;
            }
            let _ = self.watcher.unwatch(old);
            false
        });
        for path in paths {
            if !self.watched.contains(path)
                && self
                    .watcher
                    .watch(path, RecursiveMode::NonRecursive)
                    .is_ok()
            {
                self.watched.insert(path.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        super::notice,
        notify::{
            Error, Event, EventKind,
            event::{AccessKind, CreateKind, Flag},
        },
        std::sync::atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn a_lost_event_rescans_and_is_remembered() {
        let lost = AtomicBool::new(false);
        let event = |kind| Ok(Event::new(kind));
        assert!(!notice(&event(EventKind::Access(AccessKind::Any)), &lost));
        assert!(notice(&event(EventKind::Create(CreateKind::File)), &lost));
        assert!(!lost.load(Ordering::Relaxed));
        let overflow = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        assert!(notice(&Ok(overflow), &lost));
        assert!(lost.swap(false, Ordering::Relaxed));
        assert!(notice(&Err(Error::generic("queue full")), &lost));
        assert!(lost.load(Ordering::Relaxed));
    }
}
