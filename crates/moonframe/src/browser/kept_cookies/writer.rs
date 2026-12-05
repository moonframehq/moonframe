//! The thread that keeps the sign-ins: it merges each read of the store
//! with what it kept ([`record::merge`]) and saves the result when it
//! changed, off the main thread, in the order it was handed work, so an
//! older record never lands last. Its copies hand theirs to the same
//! thread.

use {
    super::{
        record::{self, Kept, Properties},
        vault::{Vault, now},
    },
    std::{
        sync::{Arc, Condvar, Mutex, mpsc},
        time::Duration,
    },
};

/// How long quitting waits for the last save.
const FLUSH: Duration = Duration::from_secs(1);

/// What the thread is handed.
enum Job {
    // keep-sorted start
    /// None are to be kept, saved ones too.
    Forget,
    /// What was kept before, restored at launch: nothing to save.
    Restored(Vec<Kept>),
    /// The session cookies a read of the store found.
    Seen(Vec<Properties>),
    // keep-sorted end
}

/// The jobs handed to the thread and not yet done.
type Pending = Arc<(Mutex<usize>, Condvar)>;

#[derive(Clone)]
pub(super) struct Writer {
    sender: mpsc::Sender<Job>,
    pending: Pending,
}

/// Does `job` to `kept`: whether that changed what is to be saved.
fn apply(kept: &mut Vec<Kept>, job: Job) -> bool {
    let next = match job {
        Job::Restored(restored) => {
            *kept = restored;
            return false;
        },
        Job::Seen(mut seen) => {
            // The store lists them in no set order.
            seen.sort();
            record::merge(kept, seen, now())
        },
        // Always saved: what is saved may not be what was restored, as
        // when restoring ran out of time.
        Job::Forget => {
            kept.clear();
            return true;
        },
    };
    let changed = *kept != next;
    *kept = next;
    changed
}

impl Writer {
    pub(super) fn new(vault: Vault) -> Self {
        let (sender, jobs) = mpsc::channel::<Job>();
        let pending: Pending = Arc::default();
        let done = pending.clone();
        let started = std::thread::Builder::new()
            .name("kept-sign-ins".to_owned())
            .spawn(move || {
                let mut kept = Vec::new();
                while let Ok(job) = jobs.recv() {
                    let mut changed = apply(&mut kept, job);
                    let mut taken = 1;
                    // A burst is saved once, as it ends.
                    while let Ok(later) = jobs.try_recv() {
                        changed |= apply(&mut kept, later);
                        taken += 1;
                    }
                    if changed {
                        vault.write(&kept);
                    }
                    let (count, settled) = &*done;
                    if let Ok(mut count) = count.lock() {
                        *count = count.saturating_sub(taken);
                        settled.notify_all();
                    }
                }
            });
        if let Err(error) = started {
            tracing::warn!(%error, "browser: kept sign-ins cannot be saved");
        }
        Self { sender, pending }
    }

    fn hand(&self, job: Job) {
        let (count, _) = &*self.pending;
        if let Ok(mut count) = count.lock() {
            *count += 1;
        }
        if self.sender.send(job).is_err()
            && let Ok(mut count) = count.lock()
        {
            *count = count.saturating_sub(1);
        }
    }

    /// `kept` were restored at launch, as saved.
    pub(super) fn restored(&self, kept: Vec<Kept>) {
        self.hand(Job::Restored(kept));
    }

    /// A read of the store found the session cookies `seen`.
    pub(super) fn seen(&self, seen: Vec<Properties>) {
        self.hand(Job::Seen(seen));
    }

    /// Forgets every kept sign-in, saved ones too.
    pub(super) fn forget(&self) {
        self.hand(Job::Forget);
    }

    /// Waits, a second at most, for every job handed to be done.
    pub(super) fn flush(&self) {
        let (count, settled) = &*self.pending;
        if let Ok(count) = count.lock() {
            let _ = settled.wait_timeout_while(count, FLUSH, |count| *count > 0);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn cookie(name: &str) -> Properties {
        [
            ("Name", name),
            ("Value", "1"),
            ("Domain", "acme.example"),
            ("Path", "/"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect()
    }

    #[test]
    fn a_read_is_kept_on_the_thread_and_forgetting_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path().join("browser-sign-ins"));
        let writer = Writer::new(vault.clone());
        writer.restored(Vec::new());
        writer.seen(vec![cookie("sid"), cookie("pref")]);
        writer.flush();
        let names: Vec<String> = vault
            .read()
            .into_iter()
            .map(|kept| kept.properties["Name"].clone())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        writer.forget();
        writer.flush();
        assert!(vault.read().is_empty());
    }

    #[test]
    fn only_a_change_is_saved() {
        let mut kept = Vec::new();
        assert!(!apply(&mut kept, Job::Restored(Vec::new())));
        assert!(apply(&mut kept, Job::Seen(vec![cookie("sid")])));
        assert!(!apply(&mut kept, Job::Seen(vec![cookie("sid")])));
        assert!(apply(&mut kept, Job::Forget));
        assert!(apply(&mut kept, Job::Forget), "even with none kept");
    }
}
