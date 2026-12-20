//! Where Moonmail keeps its files when no folder is named.
use std::{
    io,
    path::{Path, PathBuf},
};

/// The default folder of the archive `name`: in `%APPDATA%` on Windows,
/// `~/Library/Application Support` on macOS, else `$XDG_DATA_HOME` (`~/.local/share`).
pub fn data_dir(name: &str) -> io::Result<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("APPDATA")
            .map(|dir| PathBuf::from(dir).join(name))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is unset"));
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is unset"))?;
    let library = home.join("Library/Application Support").join(name);
    if cfg!(target_os = "macos") {
        return Ok(library);
    }
    let shared = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    Ok(shared_dir(&home, shared.as_deref(), library, name))
}

/// Earlier Linux builds used macOS's folder: an archive already there stays
/// in use rather than seeming lost.
fn shared_dir(home: &Path, shared: Option<&Path>, library: PathBuf, name: &str) -> PathBuf {
    let dir = shared
        // The XDG specification says to ignore relative paths.
        .filter(|path| path.is_absolute())
        .map_or_else(|| home.join(".local/share"), Path::to_owned)
        .join(name);
    if !dir.exists() && library.is_dir() {
        library
    } else {
        dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_uses_the_xdg_folder_unless_an_older_archive_exists() -> io::Result<()> {
        let home = tempfile::tempdir()?;
        let home = home.path();
        let library = home.join("Library/Application Support/moonmail");
        let dir = |shared: Option<&str>| {
            shared_dir(home, shared.map(Path::new), library.clone(), "moonmail")
        };
        let default = home.join(".local/share/moonmail");
        let custom = home.join("custom-data");
        assert_eq!(dir(None), default);
        assert_eq!(dir(Some("relative")), default);
        assert_eq!(
            shared_dir(home, Some(&custom), library.clone(), "moonmail"),
            custom.join("moonmail")
        );
        std::fs::create_dir_all(&library)?;
        assert_eq!(dir(None), library);
        std::fs::create_dir_all(&default)?;
        assert_eq!(dir(None), default);
        Ok(())
    }
}
