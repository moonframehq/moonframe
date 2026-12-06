//! One instance per app, for an app that asks
//! ([`Moonframe::single_instance`](crate::Moonframe::single_instance)): the
//! first launch holds a lock beside the app's state, keyed as `moonframe
//! pane`'s inbox is (the user's folder and the profile, so two shells never
//! run one profile's state). A second launch finds it held, leaves the
//! running app a request to come forward with the links its command line
//! carried (Windows hands a link to the app's scheme over as an argument),
//! and quits. The running app takes it as it takes pane requests.

use {
    crate::panes::{self, Request},
    moonframe_packages::relaunch::{RELAUNCH_WAIT, holding, relaunch_note},
    std::{
        fs::{File, OpenOptions, TryLockError},
        path::{Path, PathBuf},
        sync::OnceLock,
        time::{Duration, Instant},
    },
};

/// The lock this launch holds, for as long as it runs, and where it is.
static HELD: OnceLock<(PathBuf, File)> = OnceLock::new();

/// When this launch took the lock (seconds since the epoch, as requests
/// count): a hand-over left since is for it, however long it starts up.
static CLAIMED_AT: OnceLock<u64> = OnceLock::new();

/// When this launch took the instance lock, if it holds one.
pub(crate) fn claimed_at() -> Option<u64> {
    CLAIMED_AT.get().copied()
}

/// What a launch of an app that runs once finds.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Claim {
    /// It is the first: it runs, and holds the lock.
    First,
    /// Another runs already.
    Running,
}

/// The lock file beside `inbox`.
fn lock_file(inbox: &Path) -> PathBuf {
    let mut name = inbox.file_name().unwrap_or_default().to_owned();
    name.push(".lock");
    inbox.with_file_name(name)
}

/// Takes the lock beside `inbox` for this launch, if no other holds it.
/// One that cannot be made at all (no state folder) lets this launch run.
pub(crate) fn claim(inbox: &Path) -> Claim {
    let path = lock_file(inbox);
    // Claimed already, early (`Moonframe::hand_over_if_running`): a lock
    // taken again from this process would find itself in the way.
    if HELD.get().is_some_and(|(held, _)| *held == path) {
        return Claim::First;
    }
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let file = match OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) => {
            tracing::warn!("cannot make the instance lock {}: {error}", path.display());
            return Claim::First;
        },
    };
    // A relaunch of the running app left a note: it is leaving, so wait
    // for it to let go rather than hand over to it. Read again each time:
    // once the new one holds the lock it takes the note away, and another
    // launch waiting meanwhile hands over to it.
    let note = relaunch_note(&path);
    let relaunched = || {
        std::fs::metadata(&note)
            .and_then(|note| note.modified())
            .is_ok_and(|left| left.elapsed().is_ok_and(|age| age < RELAUNCH_WAIT))
    };
    let waited = Instant::now();
    let taken = loop {
        match file.try_lock() {
            Err(TryLockError::WouldBlock) if waited.elapsed() < RELAUNCH_WAIT && relaunched() => {
                std::thread::sleep(Duration::from_millis(100));
            },
            taken => break taken,
        }
    };
    match taken {
        Ok(()) => {
            let _ = std::fs::remove_file(&note);
            let _ = CLAIMED_AT.set(panes::now());
            holding(path.clone());
            let _ = HELD.set((path, file));
            Claim::First
        },
        Err(TryLockError::WouldBlock) => Claim::Running,
        Err(TryLockError::Error(error)) => {
            tracing::warn!("cannot take the instance lock {}: {error}", path.display());
            Claim::First
        },
    }
}

/// For a window run of an app that runs once, from the user's folder
/// `user` and `profile`: `None` once this launch holds the lock, else the
/// code to exit with, having asked the running app to come forward with
/// `links`.
pub(crate) fn claim_or_hand_over(
    user: &Path,
    profile: Option<&str>,
    links: Vec<String>,
) -> Option<std::process::ExitCode> {
    // A variant run is one of several windows of the app at once.
    if crate::variants::running() {
        return None;
    }
    // The inbox is named by the folder's full path, which a folder not yet
    // made has none of: make it first, so an early claim and `run`'s (after
    // `run` makes it) name the same lock.
    let _ = std::fs::create_dir_all(user);
    let inbox = panes::inbox(user, profile);
    if claim(&inbox) == Claim::First {
        return None;
    }
    Some(match hand_over(&inbox, links) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!(
                "{} is running, but cannot be told to come forward: {error}",
                crate::paths::name()
            );
            std::process::ExitCode::FAILURE
        },
    })
}

/// Asks the app running from `inbox` to come forward and open `links`.
pub(crate) fn hand_over(inbox: &Path, links: Vec<String>) -> std::io::Result<()> {
    panes::leave(inbox, &Request::forward(links)).map(|_| ())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_first_launch_holds_the_lock_and_a_second_finds_it_held() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("panes-0123");
        let path = lock_file(&inbox);
        assert_eq!(path, dir.path().join("panes-0123.lock"));
        // Another process's lock, as a running app holds it.
        let held = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .unwrap();
        held.lock().unwrap();
        assert_eq!(claim(&inbox), Claim::Running);
        drop(held);
        assert_eq!(claim(&inbox), Claim::First);
    }

    #[test]
    fn a_relaunch_waits_for_the_old_one_to_let_go() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("panes-4567");
        let path = lock_file(&inbox);
        let held = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .unwrap();
        held.lock().unwrap();
        // The old one asked for a relaunch, and lets go a moment later.
        std::fs::write(relaunch_note(&path), "1").unwrap();
        let leaving = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        let started = Instant::now();
        assert_eq!(claim(&inbox), Claim::First);
        assert!(started.elapsed() >= Duration::from_millis(200));
        assert!(!relaunch_note(&path).exists());
        leaving.join().unwrap();
    }

    #[test]
    fn a_launch_waiting_on_a_relaunch_hands_over_once_the_note_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("panes-89ab");
        let path = lock_file(&inbox);
        let held = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .unwrap();
        held.lock().unwrap();
        let note = relaunch_note(&path);
        std::fs::write(&note, "1").unwrap();
        // Another launch won the lock and took the note away.
        let taken = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::remove_file(note).unwrap();
        });
        let started = Instant::now();
        assert_eq!(claim(&inbox), Claim::Running);
        assert!(started.elapsed() < Duration::from_secs(5));
        taken.join().unwrap();
        drop(held);
    }

    #[test]
    fn a_second_launch_leaves_its_links_for_the_running_app() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("panes-0123");
        hand_over(&inbox, vec!["acme:/open?id=1".to_owned()]).unwrap();
        let taken = panes::take(&inbox);
        assert_eq!(taken.len(), 1);
        assert!(taken[0].forward);
        assert_eq!(taken[0].links, ["acme:/open?id=1"]);
    }

    #[test]
    fn a_lock_this_launch_holds_is_claimed_again_without_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("panes-cdef");
        // As an early claim leaves it: held by this process, kept here.
        let path = lock_file(&inbox);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .unwrap();
        file.lock().unwrap();
        // Ours, or the one another test in this process took first.
        let _ = HELD.set((path, file));
        let (held, _) = HELD.get().unwrap();
        let name = held.file_name().unwrap().to_str().unwrap();
        let held_inbox = held.with_file_name(name.strip_suffix(".lock").unwrap());
        assert_eq!(claim(&held_inbox), Claim::First);
        // Another app's lock is still taken as before.
        let other = dir.path().join("panes-other");
        let held = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock_file(&other))
            .unwrap();
        held.lock().unwrap();
        assert_eq!(claim(&other), Claim::Running);
    }
}
