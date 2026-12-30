//! The version whose news the user last saw. One that runs after a newer one
//! was installed, however it was, has something to tell until the user looks
//! or puts it away: what changed since then.

use std::{
    fs,
    path::PathBuf,
    sync::{Mutex, OnceLock, PoisonError},
};

/// The version last seen, while a newer one runs.
static SINCE: Mutex<Option<String>> = Mutex::new(None);

/// Where it is kept, set by [`load`], and the version running.
static KEPT: OnceLock<(PathBuf, String)> = OnceLock::new();

/// Reads what `profile`'s user last saw, at launch of `running`. The first
/// launch has nothing to tell: it starts from there.
pub fn load(profile: Option<&str>, running: &str) {
    let file = super::state_file("update-seen", profile);
    let seen = fs::read_to_string(&file).ok();
    let seen = seen.as_deref().map(str::trim);
    let first = seen.is_none_or(str::is_empty);
    *SINCE.lock().unwrap_or_else(PoisonError::into_inner) = since(seen, running);
    let _ = KEPT.set((file, running.to_owned()));
    if first {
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
    SINCE.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The user saw the news, or put them away. [`keep_seen`] keeps that for the
/// next launches.
pub fn seen() {
    *SINCE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Writes the running version to the disk as the one last seen.
pub fn keep_seen() {
    if let Some((file, running)) = KEPT.get() {
        super::keep(file, running);
    }
}

#[cfg(test)]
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
        assert_eq!(since(Some(""), "1.10.0"), None);
    }
}
