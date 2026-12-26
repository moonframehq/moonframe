//! The files and folders the user handed the app this run: picked in the
//! system's panel, dropped on a window or pasted. A native provider that
//! opens what code an agent wrote names ([`given`]) keeps to these and to
//! the app's own, as `ui.image` does.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

static GIVEN: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// The user handed the app `real`, a file or a folder, links followed.
pub fn give(real: &Path) {
    GIVEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(real.to_owned());
}

/// Whether the user handed the app `real` (links followed), or a folder
/// that holds it.
pub fn given(real: &Path) -> bool {
    let given = GIVEN.lock().unwrap_or_else(PoisonError::into_inner);
    real.ancestors().any(|path| given.contains(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_gives_what_it_holds_and_a_file_only_itself() {
        give(Path::new("/given-test/folder"));
        give(Path::new("/given-test/one.mov"));
        for (path, is) in [
            ("/given-test/folder/deep/a.mov", true),
            ("/given-test/one.mov", true),
            ("/given-test/two.mov", false),
            ("/given-test/folder-2/a.mov", false),
            ("/given-test", false),
        ] {
            assert_eq!(given(Path::new(path)), is, "{path}");
        }
    }
}
