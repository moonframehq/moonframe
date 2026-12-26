//! The files and folders the user handed each mod this run: picked in the
//! system's panel for it, dropped on it or pasted. A native provider that
//! opens what code an agent wrote names ([`given`]) keeps to these and to
//! the app's own, as `ui.image` does.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// To whom each path was given.
static GIVEN: Mutex<BTreeMap<PathBuf, BTreeSet<String>>> = Mutex::new(BTreeMap::new());

/// The user handed `to`, a mod or a component, the file or folder `real`,
/// links followed.
pub fn give(to: &str, real: &Path) {
    GIVEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(real.to_owned())
        .or_default()
        .insert(to.to_owned());
}

/// Whether the user handed `real` (links followed), or a folder that holds
/// it, to one that `counts`.
pub fn given(real: &Path, counts: impl Fn(&str) -> bool) -> bool {
    let given = GIVEN.lock().unwrap_or_else(PoisonError::into_inner);
    real.ancestors()
        .filter_map(|path| given.get(path))
        .flatten()
        .any(|to| counts(to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_gives_what_it_holds_and_a_file_only_itself() {
        give("notes", Path::new("/given-test/folder"));
        give("notes", Path::new("/given-test/one.mov"));
        for (path, is) in [
            ("/given-test/folder/deep/a.mov", true),
            ("/given-test/one.mov", true),
            ("/given-test/two.mov", false),
            ("/given-test/folder-2/a.mov", false),
            ("/given-test", false),
        ] {
            assert_eq!(given(Path::new(path), |to| to == "notes"), is, "{path}");
            assert!(!given(Path::new(path), |to| to == "mail"), "{path}");
        }
    }
}
