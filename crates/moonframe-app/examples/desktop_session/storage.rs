//! Where the example keeps its files: a folder only this user can change,
//! checked before anything is read from it or written to it.
use {
    moonframe_desktop::Error,
    std::{
        env,
        ffi::OsString,
        fs::{self, OpenOptions},
        io::{self, Write},
        path::{Path, PathBuf},
    },
};

const NAME: &str = "moonframe-desktop-session";

/// The folder a person chose, or one in their own data folder. Never the
/// shared temporary folder, where another user could have made it first.
pub fn default_folder(chosen: Option<OsString>) -> io::Result<PathBuf> {
    if let Some(chosen) = chosen.filter(|path| !path.is_empty()) {
        return Ok(chosen.into());
    }
    let absolute = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let data = if cfg!(windows) {
        absolute("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        env::home_dir().map(|home| home.join("Library/Application Support"))
    } else {
        absolute("XDG_DATA_HOME").or_else(|| env::home_dir().map(|home| home.join(".local/share")))
    };
    data.filter(|path| path.is_absolute())
        .map(|path| path.join(NAME))
        .ok_or_else(|| io::Error::other("no data folder: set MOONFRAME_SESSION_DIR"))
}

/// [`moonframe_desktop::private_folder`], with words for the terminal.
pub fn private_folder(path: &Path) -> io::Result<PathBuf> {
    moonframe_desktop::private_folder(path).map_err(|error| {
        let why = match error {
            Error::Denied => "must be your own folder, not a link, and closed to other users",
            _ => "cannot be used",
        };
        io::Error::other(format!("{} {why}", path.display()))
    })
}

/// Give a new session its first note. One deleted later stays deleted.
pub fn seed(session: &Path, note: &Path, content: &[u8]) -> io::Result<()> {
    match fs::symlink_metadata(session) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => create_once(note, content),
        Err(error) => Err(error),
    }
}

/// Write the file only if nothing has that name, not even a broken link.
fn create_once(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => file.write_all(content),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

/// Put a fresh copy of an app in `data`. It is built in a new private folder
/// and then takes the old copy's place whole, so nothing is written through
/// what was there and no file from an older copy is loaded.
pub fn stage(source: &Path, data: &Path, app: &str, natives: &[&str]) -> io::Result<PathBuf> {
    let apps = private_folder(&data.join("apps"))?;
    let staging = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(&apps)?;
    let (fresh, old) = (staging.path().join("new"), staging.path().join("old"));
    copy(source, &fresh)?;
    for native in natives {
        let provider = fresh.join("providers").join(native);
        fs::create_dir_all(&provider)?;
        fs::write(
            provider.join("provider.toml"),
            "kind = \"native\"\ninterval = 0.1\n",
        )?;
    }
    let target = apps.join(app);
    // Renaming a link moves the link, never what it points at.
    let replaced = match fs::rename(&target, &old) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    if let Err(error) = fs::rename(&fresh, &target) {
        if replaced {
            let _ = fs::rename(&old, &target);
        }
        return Err(error);
    }
    Ok(target)
}

/// `to` is new and inside a private folder, so no link can be waiting there.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod tests;
