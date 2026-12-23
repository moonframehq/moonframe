//! Paths the user just confirmed in the system's Save dialog (`app:pick` with
//! `kind = "save"`), held per sender until a provider writes there once.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
};

/// Most pending save confirmations kept at once.
const MAX_GRANTS: usize = 64;

static SAVES: OnceLock<Mutex<VecDeque<(String, PathBuf)>>> = OnceLock::new();

fn saves() -> &'static Mutex<VecDeque<(String, PathBuf)>> {
    SAVES.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn normalize(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Records that the user confirmed saving to `path` for the module `from`.
pub fn grant_save(from: &str, path: &Path) {
    let mut grants = saves().lock().unwrap_or_else(PoisonError::into_inner);
    if grants.len() >= MAX_GRANTS {
        grants.pop_front();
    }
    grants.push_back((from.to_owned(), normalize(path)));
}

/// Consumes a user-confirmed save path for `from`, returning whether it was
/// granted.
pub fn take_save(from: &str, path: &Path) -> bool {
    let target = normalize(path);
    let mut grants = saves().lock().unwrap_or_else(PoisonError::into_inner);
    let Some(at) = grants
        .iter()
        .rposition(|(owner, granted)| owner == from && *granted == target)
    else {
        return false;
    };
    grants.remove(at);
    true
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_save_grant_matches_only_its_sender_and_is_single_use() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("chat.simple");
        grant_save("shell/chat-share#1", &path);
        assert!(!take_save("other/chat-share#1", &path));
        assert!(!take_save(
            "shell/chat-share#1",
            &dir.path().join("other.simple")
        ));
        assert!(take_save("shell/chat-share#1", &path));
        assert!(!take_save("shell/chat-share#1", &path));
    }
}
