//! The version the user said Later to: automatic checks do not offer it
//! again, in this run or the next ones, only a newer one.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
};

static VERSION: Mutex<Option<String>> = Mutex::new(None);

/// Where it is kept, set by [`load`].
static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Reads what `profile`'s user put off, at launch.
pub fn load(profile: Option<&str>) {
    let file = super::state_file("update-later", profile);
    set(fs::read_to_string(&file)
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|version| !version.is_empty()));
    let _ = FILE.set(file);
}

fn set(version: Option<String>) {
    *VERSION.lock().unwrap_or_else(PoisonError::into_inner) = version;
}

/// Whether the user put `version` off, or a newer one.
pub fn put_off(version: &str) -> bool {
    VERSION
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_deref()
        .is_some_and(|held| !super::release::newer(version, held))
}

/// Puts `version` off, or with `None` offers any again. [`keep_later`] keeps
/// that for the next launches.
pub fn later(version: Option<String>) {
    set(version);
}

/// Writes what is put off now to the disk.
pub fn keep_later() {
    if let Some(file) = FILE.get() {
        write(file);
    }
}

/// One at a time, each writing the latest choice: whichever of two comes
/// last, the file ends with what the user last chose.
fn write(file: &Path) {
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let version = VERSION
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    super::keep(file, version.as_deref().unwrap_or_default());
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn only_the_version_put_off_is_held_back() {
        later(Some("1.2.0".to_owned()));
        assert!(put_off("1.2.0"));
        assert!(put_off("1.1.9"), "nor is an older one");
        assert!(!put_off("1.2.1"), "a newer one is offered");

        // A write late for an earlier choice writes the latest one.
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("update-later");
        later(Some("1.3.0".to_owned()));
        write(&file);
        assert_eq!(fs::read_to_string(&file).expect("kept"), "1.3.0");

        later(None);
        assert!(!put_off("1.2.0"));
        write(&file);
        assert_eq!(fs::read_to_string(&file).expect("kept"), "");
    }
}
