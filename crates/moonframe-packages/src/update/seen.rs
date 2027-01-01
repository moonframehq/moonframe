//! The version whose news the user last saw. One that runs after a newer one
//! was installed, however it was, has something to tell until the user looks
//! or puts it away: what changed since then.

use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, OnceLock, PoisonError},
};

/// What this run's user last saw, set by [`load`].
static SEEN: OnceLock<Seen> = OnceLock::new();

struct Seen {
    /// Where the version last seen is kept.
    file: PathBuf,
    running: String,
    /// The version last seen, while a newer one runs.
    since: Mutex<Option<String>>,
}

impl Seen {
    /// Reads `file`, and whether it had a version: the first launch of
    /// `running` finds none.
    fn read(file: PathBuf, running: &str) -> (Self, bool) {
        let seen = fs::read_to_string(&file).ok();
        let seen = seen.as_deref().map(str::trim).filter(|it| !it.is_empty());
        let found = seen.is_some();
        let since = Mutex::new(since(seen, running));
        let running = running.to_owned();
        let read = Self {
            file,
            running,
            since,
        };
        (read, found)
    }

    fn since(&self) -> Option<String> {
        self.since
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn put_away(&self) {
        *self.since.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn keep(&self) {
        super::keep(&self.file, &self.running);
    }
}

/// Reads what `profile`'s user last saw, at launch of `running`. The first
/// launch has nothing to tell: it starts from there.
pub fn load(profile: Option<&str>, running: &str) {
    let file = super::state_file("update-seen", profile);
    let (seen, found) = Seen::read(file, running);
    let _ = SEEN.set(seen);
    if !found {
        std::thread::spawn(keep_seen);
    }
}

/// The version to tell the news from, if `running` is newer than `seen`. An
/// older one put back has none.
fn since(seen: Option<&str>, running: &str) -> Option<String> {
    seen.filter(|seen| super::release::newer(running, seen))
        .map(str::to_owned)
}

/// The version the running one's news start from, until they are [`seen`].
pub fn news_since() -> Option<String> {
    SEEN.get()?.since()
}

/// The user saw the news, or put them away. [`keep_seen`] keeps that for the
/// next launches.
pub fn seen() {
    if let Some(seen) = SEEN.get() {
        seen.put_away();
    }
}

/// Writes the running version to the disk as the one last seen.
pub fn keep_seen() {
    if let Some(seen) = SEEN.get() {
        seen.keep();
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn only_a_newer_version_has_news() {
        assert_eq!(since(Some("1.9.0"), "1.10.0").as_deref(), Some("1.9.0"));
        assert_eq!(since(Some("1.10.0"), "1.10.0"), None);
        assert_eq!(
            since(Some("1.11.0"), "1.10.0"),
            None,
            "an older one put back"
        );
        assert_eq!(since(None, "1.10.0"), None, "the first launch");
    }

    #[test]
    fn news_last_over_launches_and_updates_until_they_are_seen() {
        let dir = tempfile::tempdir().expect("tempdir");
        let launch = |running| Seen::read(dir.path().join("state/update-seen"), running);

        let (first, found) = launch("1.0.0");
        assert!(!found);
        assert_eq!(first.since(), None);
        first.keep();

        // Not looked at, they go on from the same version.
        for running in ["1.1.0", "1.1.0", "1.2.0"] {
            let (seen, found) = launch(running);
            assert!(found);
            assert_eq!(seen.since().as_deref(), Some("1.0.0"), "{running}");
        }

        let (seen, _) = launch("1.2.0");
        seen.put_away();
        assert_eq!(seen.since(), None);
        seen.keep();
        assert_eq!(launch("1.2.0").0.since(), None);
        assert_eq!(launch("1.3.0").0.since().as_deref(), Some("1.2.0"));
    }
}
