//! Files and folders opened exactly where a path without links names them: a
//! link that takes the place of any part of it, between the look at where it
//! leads and the read, fails the read instead of redirecting it.

use std::{fs::File, io, path::Path};

/// What a folder holds under one name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum About {
    // keep-sorted start
    File(u64),
    Folder,
    /// To be followed by who asks.
    Link,
    Other,
    // keep-sorted end
}

/// Opens the regular file at `real`, which has no link in it.
pub(super) fn file(real: &Path) -> io::Result<File> {
    let file = os::open(real, false)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok(file)
}

/// What the folder at `real`, which has no link in it, holds.
pub(super) fn entries(real: &Path) -> io::Result<Vec<(String, About)>> {
    os::entries(&os::open(real, true)?, real)
}

/// What is at `real`, which has no link in it.
pub(super) fn about(real: &Path) -> About {
    if let Ok(file) = file(real) {
        return file
            .metadata()
            .map_or(About::Other, |about| About::File(about.len()));
    }
    match os::open(real, true) {
        Ok(_) => About::Folder,
        Err(_) => About::Other,
    }
}

#[cfg(unix)]
mod os {
    use {
        super::About,
        rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, open as at_root, openat, statat},
        std::{
            fs::File,
            io,
            path::{Component, Path},
        },
    };

    /// Going through a folder takes no right to list it.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const THROUGH: OFlags = OFlags::PATH;
    #[cfg(target_vendor = "apple")]
    const THROUGH: OFlags = OFlags::from_bits_retain(libc::O_SEARCH as u32);
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    const THROUGH: OFlags = OFlags::RDONLY;

    /// One name at a time from `/`, following no link.
    pub(super) fn open(real: &Path, folder: bool) -> io::Result<File> {
        let plain = OFlags::CLOEXEC.union(OFlags::NOFOLLOW);
        let through = THROUGH.union(OFlags::DIRECTORY).union(plain);
        let last = if folder {
            OFlags::RDONLY.union(OFlags::DIRECTORY).union(plain)
        } else {
            // A pipe is opened without waiting for who writes to it.
            OFlags::RDONLY.union(OFlags::NONBLOCK).union(plain)
        };
        let mut at = at_root("/", through, Mode::empty())?;
        let mut parts = real.components().peekable();
        if parts.next() != Some(Component::RootDir) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        while let Some(part) = parts.next() {
            let Component::Normal(name) = part else {
                return Err(io::ErrorKind::InvalidInput.into());
            };
            let flags = if parts.peek().is_some() {
                through
            } else {
                last
            };
            at = openat(&at, name, flags, Mode::empty())?;
        }
        Ok(File::from(at))
    }

    pub(super) fn entries(folder: &File, _: &Path) -> io::Result<Vec<(String, About)>> {
        let mut found = Vec::new();
        for entry in Dir::read_from(folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let Ok(stat) = statat(folder, name, AtFlags::SYMLINK_NOFOLLOW) else {
                continue;
            };
            let about = match FileType::from_raw_mode(stat.st_mode) {
                FileType::RegularFile => About::File(u64::try_from(stat.st_size).unwrap_or(0)),
                FileType::Directory => About::Folder,
                FileType::Symlink => About::Link,
                _ => About::Other,
            };
            found.push((name.to_string_lossy().into_owned(), about));
        }
        Ok(found)
    }
}

#[cfg(windows)]
mod os {
    use {
        super::About,
        std::{
            ffi::OsString,
            fs::{self, File, OpenOptions},
            io,
            os::windows::{ffi::OsStringExt as _, fs::OpenOptionsExt as _, io::AsRawHandle as _},
            path::Path,
        },
        windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE,
            GetFinalPathNameByHandleW,
        },
    };

    /// Opened, then refused unless it is where `real` says. What is open can't
    /// be moved, nor can a folder it is in, until it is closed.
    pub(super) fn open(real: &Path, folder: bool) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        if folder {
            // What opens a folder at all.
            options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        let file = options.open(real)?;
        if path(&file)?.as_os_str() != real.as_os_str() || file.metadata()?.is_dir() != folder {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(file)
    }

    /// Where `file` is, as `Path::canonicalize` writes it.
    #[allow(unsafe_code)]
    fn path(file: &File) -> io::Result<std::path::PathBuf> {
        let mut name = vec![0_u16; 512];
        loop {
            let room = u32::try_from(name.len()).map_err(io::Error::other)?;
            // SAFETY: the handle is open while `file` is, and `room` is the
            // length of `name`.
            let long = unsafe {
                GetFinalPathNameByHandleW(file.as_raw_handle(), name.as_mut_ptr(), room, 0)
            };
            let long = usize::try_from(long).map_err(io::Error::other)?;
            if long == 0 {
                return Err(io::Error::last_os_error());
            }
            if long < name.len() {
                return Ok(OsString::from_wide(&name[..long]).into());
            }
            name.resize(long + 1, 0);
        }
    }

    pub(super) fn entries(_: &File, real: &Path) -> io::Result<Vec<(String, About)>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(real)?.flatten() {
            let Ok(about) = entry.metadata() else {
                continue;
            };
            let about = if about.is_symlink() {
                About::Link
            } else if about.is_dir() {
                About::Folder
            } else {
                About::File(about.len())
            };
            found.push((entry.file_name().to_string_lossy().into_owned(), about));
        }
        Ok(found)
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        std::{fs, os::unix::fs::symlink},
    };

    #[test]
    fn a_link_put_in_the_place_of_any_part_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("in/deep")).unwrap();
        fs::create_dir_all(root.join("out/deep")).unwrap();
        fs::write(root.join("in/deep/a.txt"), "shared").unwrap();
        fs::write(root.join("out/deep/a.txt"), "secret").unwrap();
        let (deep, file_in) = (root.join("in/deep"), root.join("in/deep/a.txt"));
        assert_eq!(
            io::read_to_string(file(&file_in).unwrap()).unwrap(),
            "shared"
        );
        let mut listed = entries(&deep).unwrap();
        listed.retain(|(name, _)| !name.starts_with('.'));
        assert_eq!(listed, [("a.txt".to_owned(), About::File(6))]);

        // The file itself.
        fs::remove_file(&file_in).unwrap();
        symlink(root.join("out/deep/a.txt"), &file_in).unwrap();
        assert!(file(&file_in).is_err());
        assert_eq!(about(&file_in), About::Other);
        // Its folder.
        fs::remove_dir_all(&deep).unwrap();
        symlink(root.join("out/deep"), &deep).unwrap();
        assert!(file(&file_in).is_err());
        assert!(entries(&deep).is_err());
        // One further up.
        fs::remove_dir_all(root.join("in")).unwrap();
        symlink(root.join("out"), root.join("in")).unwrap();
        assert!(file(&file_in).is_err());
        assert!(entries(&deep).is_err());
    }

    #[test]
    fn what_is_no_file_is_not_read_and_not_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        assert!(file(&root).is_err());
        assert_eq!(about(&root), About::Folder);
        let pipe = root.join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        assert!(file(&pipe).is_err());
        assert!(file(Path::new("a.txt")).is_err());
    }
}
