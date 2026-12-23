//! The files the user named in a save panel (`app:pick` with
//! `kind = "save"`). A path in a message proves nothing, as any mod may send
//! one: a native provider writes where a message says only when
//! [`take_save`] finds the user chose it there.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// The most kept: a panel's file is mostly written at once.
const MOST: usize = 64;

/// Who asked for each file, oldest first.
static NAMED: Mutex<Vec<(String, PathBuf)>> = Mutex::new(Vec::new());

/// The user named `path` in the save panel that `from` opened: the host's to
/// say, before `from` hears of it.
pub fn allow_save(from: &str, path: &Path) {
    let mut named = NAMED.lock().unwrap_or_else(PoisonError::into_inner);
    if named.len() >= MOST {
        named.remove(0);
    }
    named.push((from.to_owned(), path.to_owned()));
}

/// Whether the user named `path` for `from`. Good for one file: the next
/// time over it is asked again.
pub fn take_save(from: &str, path: &Path) -> bool {
    let mut named = NAMED.lock().unwrap_or_else(PoisonError::into_inner);
    let found = named
        .iter()
        .position(|(asked, named)| asked == from && named == path);
    found.map(|at| named.remove(at)).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_written_once_and_only_by_who_asked() {
        let path = Path::new("/out/trip.simple");
        assert!(!take_save("shell/a#1", path));
        allow_save("shell/a#1", path);
        assert!(!take_save("other", path));
        assert!(!take_save("shell/a#1", Path::new("/out/else.simple")));
        assert!(take_save("shell/a#1", path));
        assert!(!take_save("shell/a#1", path));
    }
}
