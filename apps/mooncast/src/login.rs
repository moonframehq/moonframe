//! Opening Mooncast at login. Each system has a place of the user's own that
//! names what to start: a launch agent on macOS, an autostart entry on Linux,
//! the `Run` key on Windows (`system/*/login.rs`). It names this executable
//! where it was when turned on; [`refresh`] names the one running once that
//! is gone.

use {crate::system::login as place, std::io};

pub(crate) fn is_on() -> bool {
    place::read().is_some()
}

/// Turns it on or off, from the next login: this run goes on either way.
pub(crate) fn set(on: bool) {
    let done = if on {
        write()
    } else {
        place::remove()
    };
    if let Err(error) = done {
        tracing::warn!("cannot change opening at login: {error}");
    }
}

/// Names this executable, if it is on and the one it names is gone. Another
/// build run beside that one leaves it alone.
pub(crate) fn refresh() {
    let gone = |entry: String| !place::named(&entry).is_some_and(|program| program.is_file());
    if place::read().is_some_and(gone) {
        set(true);
    }
}

fn write() -> io::Result<()> {
    let program = std::env::current_exe()?;
    let keys = std::env::var("MOONCAST_KEYS").ok();
    let entry = place::entry(&program, keys.as_deref())
        .ok_or_else(|| io::Error::other("its path is not text"))?;
    if place::read().is_some_and(|now| now == entry) {
        return Ok(());
    }
    place::write(&entry)
}

/// `file` with `text`, whole or not at all: the system may read it any time.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn write_file(file: &std::path::Path, text: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut part = file.as_os_str().to_owned();
    part.push(".part");
    std::fs::write(&part, text)?;
    std::fs::rename(&part, file)
}

/// Removes `file`; gone already is gone.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn remove_file(file: &std::path::Path) -> io::Result<()> {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_written_whole_and_removed() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("made/entry");
        write_file(&file, "text").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "text");
        remove_file(&file).unwrap();
        assert!(!file.exists());
        remove_file(&file).unwrap();
    }
}
