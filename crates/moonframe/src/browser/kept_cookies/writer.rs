//! The thread that keeps the sign-ins: it merges each read of the store
//! with what it kept ([`record::merge`]) and saves the result when it
//! changed, off the main thread, in the order it was handed work, so an
//! older record never lands last. Its copies hand theirs to the same
//! thread.

use {
    super::{
        record::{self, Kept, Properties, Saved},
        vault::{Vault, now},
    },
    std::{
        sync::{Arc, Condvar, Mutex, mpsc},
        time::Duration,
    },
};

/// How often the instance lock is tried when it cannot be taken at all, 50
/// ms apart.
const LOCK_TRIES: usize = 40;

/// How long quitting waits for the last save.
const FLUSH: Duration = Duration::from_secs(1);

/// What the thread is handed.
enum Job {
    // keep-sorted start
    /// None seen before a time are to be kept, saved ones too.
    Forget(u64),
    /// What was saved before, restored at launch: nothing to save.
    Restored(Saved),
    /// The session cookies a read of the store begun at a time found.
    Seen(Vec<Properties>, u64),
    // keep-sorted end
}

/// The jobs handed to the thread and not yet done.
type Pending = Arc<(Mutex<usize>, Condvar)>;

#[derive(Clone)]
pub(super) struct Writer {
    sender: mpsc::Sender<Job>,
    pending: Pending,
}

/// Does `job` to `saved`: whether that changed what is to be saved.
fn apply(saved: &mut Saved, job: Job) -> bool {
    match job {
        Job::Restored(restored) => {
            *saved = restored;
            false
        },
        Job::Seen(mut seen, begun) => {
            // The store lists them in no set order.
            seen.sort();
            // One new is first seen when the read began, not when it came
            // back: a read begun before a forget never passes it.
            let next = record::merge(&saved.kept, seen, begun);
            let changed = saved.kept != next;
            saved.kept = next;
            changed
        },
        // The cookies stay remembered, with when each was first seen, so
        // none still in the store looks new and is saved again; always
        // saved, as when restoring ran out of time.
        Job::Forget(asked) => {
            saved.forgotten = saved.forgotten.max(asked);
            true
        },
    }
}

/// Saves `saved` under the instance lock, which every instance of the app
/// takes to read and save, so none saves between another's read and save.
/// The lock waits while another holds it; one that cannot be taken at all
/// is tried again for two seconds, and nothing is ever saved without it.
fn save(vault: &Vault, saved: &mut Saved, base: &mut Vec<Kept>) {
    for _ in 0..LOCK_TRIES {
        if vault.locked(|| write(vault, saved, base)).is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    tracing::error!("browser: kept sign-ins not saved: their lock cannot be taken");
}

/// Writes `saved` over what is saved: after the latest forget any
/// instance saved, keeping the sign-ins other instances saved, less what
/// this one had (`base`) and no longer has. `base` then moves on by the
/// changes that reached storage, read back ([`record::advance`]).
fn write(vault: &Vault, saved: &mut Saved, base: &mut Vec<Kept>) {
    let disk = vault.read();
    saved.forgotten = saved.forgotten.max(disk.forgotten);
    let kept = record::rebase(&disk.kept, base, &saved.kept);
    vault.write(&kept, saved.forgotten);
    *base = record::advance(base, &saved.kept, &vault.read().kept);
}

impl Writer {
    pub(super) fn new(vault: Vault) -> Self {
        let (sender, jobs) = mpsc::channel::<Job>();
        let pending: Pending = Arc::default();
        let done = pending.clone();
        let started = std::thread::Builder::new()
            .name("kept-sign-ins".to_owned())
            .spawn(move || {
                let mut saved = Saved::default();
                // What this instance last saved, or restored.
                let mut base = Vec::new();
                while let Ok(job) = jobs.recv() {
                    if let Job::Restored(restored) = &job {
                        base.clone_from(&restored.kept);
                    }
                    let mut changed = apply(&mut saved, job);
                    let mut taken = 1;
                    // A burst is saved once, as it ends.
                    while let Ok(later) = jobs.try_recv() {
                        if let Job::Restored(restored) = &later {
                            base.clone_from(&restored.kept);
                        }
                        changed |= apply(&mut saved, later);
                        taken += 1;
                    }
                    if changed {
                        save(&vault, &mut saved, &mut base);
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

    /// `saved` was restored at launch.
    pub(super) fn restored(&self, saved: Saved) {
        self.hand(Job::Restored(saved));
    }

    /// A read of the store, `begun` then, found the session cookies `seen`.
    pub(super) fn seen(&self, seen: Vec<Properties>, begun: u64) {
        self.hand(Job::Seen(seen, begun));
    }

    /// Forgets every sign-in seen until now, saved ones too, in every
    /// instance of the app.
    pub(super) fn forget(&self) {
        // When it was asked, not when the thread gets to it: a sign-in read
        // after the ask counts as after it.
        self.hand(Job::Forget(now()));
    }

    /// Waits, a second at most, for every job handed to be done.
    pub(super) fn flush(&self) {
        self.wait(FLUSH);
    }

    /// Whether every job handed was done within `limit`.
    fn wait(&self, limit: Duration) -> bool {
        let (count, settled) = &*self.pending;
        count.lock().is_ok_and(|count| {
            settled
                .wait_timeout_while(count, limit, |count| *count > 0)
                .is_ok_and(|(_, waited)| !waited.timed_out())
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Waits for what `writer` was handed to be saved, which takes a busy
    /// machine longer than quitting waits.
    fn settle(writer: &Writer) {
        assert!(writer.wait(Duration::from_secs(30)), "not saved in time");
    }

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
        writer.restored(Saved::default());
        writer.seen(vec![cookie("sid"), cookie("pref")], now());
        settle(&writer);
        assert_eq!(vault.read().kept.len(), 2);
        writer.forget();
        settle(&writer);
        assert!(vault.read().kept.is_empty());
    }

    /// Two instances of the app: the user has one forget, and the other,
    /// still holding the cookie, never saves it back.
    #[test]
    fn another_instance_never_brings_back_what_one_forgot() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path().join("browser-sign-ins"));
        let one = Writer::new(vault.clone());
        let other = Writer::new(vault.clone());
        let restored = record::merge(&[], vec![cookie("sid")], now() - 10);
        for writer in [&one, &other] {
            writer.restored(Saved {
                kept: restored.clone(),
                forgotten: 0,
            });
        }
        one.forget();
        settle(&one);
        other.seen(vec![cookie("sid"), cookie("pref")], now());
        settle(&other);
        let names: Vec<_> = vault
            .read()
            .kept
            .iter()
            .map(|kept| kept.properties["Name"].clone())
            .collect();
        assert!(!names.contains(&"sid".to_owned()), "{names:?}");
    }

    /// A read begun before a forget and back after it: what it found is not
    /// saved, as begun before.
    #[test]
    fn a_read_begun_before_a_forget_never_passes_it() {
        let mut saved = Saved::default();
        let begun = now();
        assert!(apply(&mut saved, Job::Forget(now())));
        apply(&mut saved, Job::Seen(vec![cookie("sid")], begun));
        assert_eq!(
            record::encode(&saved.kept, saved.forgotten, now(), 64 * 1024),
            Some(format!(
                "{{\"cookies\":[],\"forgotten\":{}}}",
                saved.forgotten
            ))
        );
    }

    /// The thread gets to a forget late, after a sign-in read once it was
    /// asked: that sign-in is kept.
    #[test]
    fn a_late_forget_keeps_a_sign_in_read_after_it_was_asked() {
        let mut saved = Saved::default();
        let asked = now();
        let begun = now();
        apply(&mut saved, Job::Seen(vec![cookie("sid")], begun));
        apply(&mut saved, Job::Forget(asked));
        let text = record::encode(&saved.kept, saved.forgotten, now(), 64 * 1024).unwrap();
        assert_eq!(record::decode(&text, now()).kept.len(), 1);
    }

    /// A sign-in seen right after a forget, within its millisecond, is kept.
    #[test]
    fn a_sign_in_after_a_forget_is_kept() {
        let mut saved = Saved::default();
        assert!(apply(&mut saved, Job::Forget(now())));
        assert!(apply(&mut saved, Job::Seen(vec![cookie("sid")], now())));
        let text = record::encode(&saved.kept, saved.forgotten, now(), 64 * 1024).unwrap();
        assert_eq!(record::decode(&text, now()).kept.len(), 1);
    }

    /// Two instances, each signed in to its own site: both are saved, and
    /// one signing out drops only its own.
    #[test]
    fn instances_keep_each_others_sign_ins() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path().join("browser-sign-ins"));
        let one = Writer::new(vault.clone());
        let other = Writer::new(vault.clone());
        one.restored(Saved::default());
        other.restored(Saved::default());
        one.seen(vec![cookie("mine")], now());
        settle(&one);
        other.seen(vec![cookie("theirs")], now());
        settle(&other);
        let names = |vault: &Vault| {
            let mut names: Vec<_> = vault
                .read()
                .kept
                .iter()
                .map(|kept| kept.properties["Name"].clone())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(&vault), ["mine", "theirs"]);
        one.seen(Vec::new(), now());
        settle(&one);
        assert_eq!(names(&vault), ["theirs"]);
    }

    /// More sign-ins than fit: those left out are saved once others go
    /// and there is room, though they never changed.
    #[test]
    fn a_sign_in_left_out_is_saved_when_there_is_room() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path().join("browser-sign-ins"));
        let writer = Writer::new(vault.clone());
        writer.restored(Saved::default());
        let big = |n: usize| {
            let mut cookie = cookie(&format!("big{n:03}"));
            cookie.insert("Value".to_owned(), "x".repeat(400));
            cookie
        };
        writer.seen((0..400).map(big).collect(), now());
        settle(&writer);
        let first = vault.read().kept.len();
        assert!(first < 400, "not all fit: {first}");
        writer.seen((350..400).map(big).collect(), now());
        settle(&writer);
        assert_eq!(vault.read().kept.len(), 50, "all that is left fits now");
    }

    /// Two instances restore `sid`; one signs out of it, then the other
    /// saves twice, about other cookies: `sid` stays gone.
    #[test]
    fn another_instance_never_writes_back_a_cookie_one_removed() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::new(dir.path().join("browser-sign-ins"));
        let one = Writer::new(vault.clone());
        let other = Writer::new(vault.clone());
        let restored = record::merge(&[], vec![cookie("sid")], now());
        vault.write(&restored, 0);
        for writer in [&one, &other] {
            writer.restored(Saved {
                kept: restored.clone(),
                forgotten: 0,
            });
        }
        one.seen(Vec::new(), now());
        settle(&one);
        other.seen(vec![cookie("sid"), cookie("a")], now());
        settle(&other);
        other.seen(vec![cookie("sid"), cookie("a"), cookie("b")], now());
        settle(&other);
        let names: Vec<_> = vault
            .read()
            .kept
            .iter()
            .map(|kept| kept.properties["Name"].clone())
            .collect();
        assert!(!names.contains(&"sid".to_owned()), "{names:?}");
        assert!(names.contains(&"b".to_owned()), "{names:?}");
    }

    #[test]
    fn only_a_change_is_saved() {
        let mut saved = Saved::default();
        assert!(!apply(&mut saved, Job::Restored(Saved::default())));
        assert!(apply(&mut saved, Job::Seen(vec![cookie("sid")], now())));
        assert!(!apply(&mut saved, Job::Seen(vec![cookie("sid")], now())));
        assert!(apply(&mut saved, Job::Forget(now())));
        assert!(apply(&mut saved, Job::Forget(now())), "even with none kept");
    }
}
