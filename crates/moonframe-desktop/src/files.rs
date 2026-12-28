//! Private files written whole or not at all, shared by drafts and sessions.
use {
    crate::Error,
    std::{
        fs::{self, File, OpenOptions},
        io::{self, Read, Write},
        path::{Path, PathBuf},
    },
};

/// Map an I/O failure to a stable code. Never carries the path.
pub(crate) fn code(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::PermissionDenied => Error::Denied,
        io::ErrorKind::AlreadyExists => Error::Conflict,
        io::ErrorKind::NotFound => Error::Stale,
        io::ErrorKind::WouldBlock => Error::Busy,
        _ => Error::Unavailable,
    }
}

/// A name beside `path` that nothing else picks. Short whatever the
/// document is called, so a long name can still be saved.
pub(crate) fn beside(path: &Path, suffix: &str) -> Result<PathBuf, Error> {
    path.file_name().ok_or(Error::Invalid)?;
    Ok(path.with_file_name(format!(".moonframe-{}.{suffix}", uuid::Uuid::new_v4())))
}

/// Open a regular file without following a link in its last component.
pub(crate) fn open(path: &Path) -> Result<Option<File>, Error> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => {},
        Ok(_) => return Err(Error::Denied),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(code(error)),
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(code(error)),
    };
    if !file.metadata().map_err(code)?.is_file() {
        return Err(Error::Denied);
    }
    Ok(Some(file))
}

pub(crate) fn read(file: &mut File, limit: usize) -> Result<Vec<u8>, Error> {
    let mut content = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut content)
        .map_err(code)?;
    if content.len() > limit {
        return Err(Error::TooLarge);
    }
    Ok(content)
}

/// A new file only this user can read.
pub(crate) fn create(path: &Path) -> Result<File, Error> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    private(&mut options);
    options.open(path).map_err(code)
}

fn private(_options: &mut OpenOptions) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        _options.mode(0o600);
    }
}

/// Create the folder for this user only, if it is missing.
pub(crate) fn folder(path: &Path) -> Result<(), Error> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path).map_err(code)
}

/// A folder for this user's private files, created if it is missing. Returns
/// its path without links, for everything that follows.
///
/// `Denied` for an existing one that is a link, belongs to another user or
/// can be changed by others, its group included: its files could already be
/// someone else's. So is one below a folder where others may rename things,
/// as they could swap it later. Nothing is repaired. Windows keeps folders to
/// their user through inherited permissions instead.
pub fn private_folder(path: &Path) -> Result<PathBuf, Error> {
    let path = std::path::absolute(path).map_err(code)?;
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(Error::Invalid);
    };
    folder(parent)?;
    let path = parent.canonicalize().map_err(code)?.join(name);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let user = rustix::process::geteuid().as_raw();
        // Not always 0: a sandbox can show the system's files as another's.
        let system = Path::new("/").symlink_metadata().map_err(code)?.uid();
        for above in path.ancestors().skip(1) {
            let meta = above.symlink_metadata().map_err(code)?;
            if !keeps_names(meta.uid(), meta.mode(), &[user, 0, system]) {
                return Err(Error::Denied);
            }
        }
    }
    match path.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => folder(&path)?,
        Err(error) => return Err(code(error)),
        Ok(_) => {},
    }
    // Looked at again, in case another user just made it.
    let meta = path.symlink_metadata().map_err(code)?;
    if !meta.is_dir() {
        return Err(Error::Denied);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let user = rustix::process::geteuid().as_raw();
        if meta.uid() != user || meta.mode() & 0o022 != 0 {
            return Err(Error::Denied);
        }
    }
    Ok(path)
}

/// Whether only `trusted` users can rename what others have in this folder. A
/// sticky one, such as /tmp, lets just the owners of a name and the folder.
#[cfg(unix)]
fn keeps_names(owner: u32, mode: u32, trusted: &[u32]) -> bool {
    trusted.contains(&owner) && (mode & 0o022 == 0 || mode & 0o1000 != 0)
}

/// The lock file at `path`, created when missing and never removed, so all
/// processes lock the same file. Never follows a link. Dropping it unlocks.
pub(crate) fn lock_file(path: &Path, wait: bool) -> Result<File, Error> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    private(&mut options);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(code)?;
    if wait {
        file.lock().map_err(code)?;
    } else {
        file.try_lock().map_err(|_| Error::Busy)?;
    }
    Ok(file)
}

/// Replace `path` through a temporary file, so a crash leaves one whole.
pub(crate) fn write(path: &Path, parts: &[&[u8]]) -> Result<(), Error> {
    let temp = beside(path, "tmp")?;
    let written = (|| {
        let mut file = create(&temp)?;
        for part in parts {
            file.write_all(part).map_err(code)?;
        }
        file.sync_all().map_err(code)?;
        fs::rename(&temp, path).map_err(code)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written?;
    sync_folder(path);
    Ok(())
}

/// Make a rename durable where folders can be synced. The content is whole
/// either way.
pub(crate) fn sync_folder(_path: &Path) {
    #[cfg(unix)]
    if let Some(Ok(folder)) = _path.parent().map(File::open) {
        let _ = folder.sync_all();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use {
        super::*,
        std::os::unix::fs::{PermissionsExt, symlink},
    };

    type Test = Result<(), Box<dyn std::error::Error>>;

    fn set(path: &Path, mode: u32) -> io::Result<()> {
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }

    /// A new folder only this user can change, whatever their umask.
    fn private_dir() -> io::Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        set(dir.path(), 0o700)?;
        Ok(dir)
    }

    #[test]
    fn a_private_folder_is_made_for_this_user_only() -> Test {
        let root = private_dir()?;
        let made = private_folder(&root.path().join("above/data"))?;
        assert_eq!(fs::metadata(&made)?.permissions().mode() & 0o777, 0o700);
        assert_eq!(private_folder(&made)?, made);
        Ok(())
    }

    #[test]
    fn a_link_or_a_folder_others_can_change_is_never_private() -> Test {
        let root = private_dir()?;
        let (link, open) = (root.path().join("link"), root.path().join("open"));
        fs::create_dir(&open)?;
        symlink(&open, &link)?;
        set(&open, 0o700)?;
        assert_eq!(private_folder(&link), Err(Error::Denied));
        assert_eq!(private_folder(&link.join("")), Err(Error::Denied));
        for mode in [0o770, 0o702] {
            set(&open, mode)?;
            assert_eq!(private_folder(&open), Err(Error::Denied));
        }
        for mode in [0o770, 0o702, 0o777] {
            set(&open, mode)?;
            assert_eq!(private_folder(&open.join("data")), Err(Error::Denied));
            assert_eq!(private_folder(&open.join("a/b")), Err(Error::Denied));
        }
        set(&open, 0o1777)?;
        assert!(private_folder(&open.join("data")).is_ok(), "sticky");
        // The system's own folder, unless the tests run as the system.
        if !rustix::process::geteuid().is_root() {
            assert_eq!(private_folder(Path::new("/usr")), Err(Error::Denied));
        }
        Ok(())
    }

    #[test]
    fn a_folder_above_must_be_the_users_or_the_systems() {
        let safe = |owner, mode| keeps_names(owner, mode, &[501, 0]);
        assert!(safe(501, 0o755) && safe(0, 0o755) && safe(0, 0o1777));
        assert!(!safe(501, 0o775) && !safe(0, 0o757));
        assert!(!safe(502, 0o755) && !safe(502, 0o1777), "another user's");
    }

    #[test]
    fn a_lock_is_never_made_through_a_link() -> Test {
        let root = tempfile::tempdir()?;
        let (link, victim) = (root.path().join("lock"), root.path().join("victim"));
        symlink(&victim, &link)?;
        assert!(lock_file(&link, true).is_err());
        assert!(!victim.exists());
        Ok(())
    }
}
