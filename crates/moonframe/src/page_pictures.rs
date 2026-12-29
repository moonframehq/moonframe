//! The pictures `app:page` takes of a mod's pages: PNGs in the image cache,
//! where its `ui.image` shows them, in a folder for each mod. An agent is
//! given one only of the mod it asked ([`read`]).

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime},
};

/// The most a mod keeps, the newest: more than a chat's steps show.
const MOST: usize = 50;
/// How long one is kept at most, once another is taken.
const AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Largest one an agent is given.
#[cfg(any(feature = "acp", feature = "chat", test))]
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// How a PNG starts.
#[cfg(any(feature = "acp", feature = "chat", test))]
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Where the pictures of the mod `owner` are, whose name is a folder's.
fn folder(images: &Path, owner: &str) -> PathBuf {
    let owner = owner.split('#').next().unwrap_or(owner);
    images.join("pages").join(owner)
}

/// Keeps `png` for the mod `owner`, and lets go of its oldest.
pub(crate) fn keep(images: &Path, owner: &str, png: &[u8]) -> io::Result<PathBuf> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = folder(images, owner);
    private(&folder)?;
    let now = SystemTime::now();
    let since = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    // Its name says its age, and is no other's: another copy of the app may
    // write here too.
    let name = format!(
        "{:013}-{}-{next}.png",
        since.as_millis(),
        std::process::id()
    );
    let path = folder.join(name);
    fs::write(&path, png)?;
    trim(&folder, now);
    Ok(path)
}

#[cfg(unix)]
fn private(folder: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
}

#[cfg(not(unix))]
fn private(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)
}

fn trim(folder: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut kept: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            Some((entry.metadata().ok()?.modified().ok()?, entry.path()))
        })
        .collect();
    kept.sort();
    let many = kept.len().saturating_sub(MOST);
    for (index, (at, path)) in kept.iter().enumerate() {
        let old = now.duration_since(*at).is_ok_and(|age| age > AGE);
        if index < many || old {
            // Another copy of the app may have done it already.
            let _ = fs::remove_file(path);
        }
    }
}

/// The picture at `path`, if it is one of the mod `owner`'s. The mod names
/// it and may have a program that writes there, so no link is followed on the
/// way, and only a PNG is read.
#[cfg(any(feature = "acp", feature = "chat", test))]
pub(crate) fn read(images: &Path, owner: &str, path: &str) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let path = Path::new(path);
    let name = path
        .file_name()
        .filter(|_| path.parent() == Some(&folder(images, owner)))
        .ok_or("`picture` is not one `app:page` took for this mod")?;
    let gone = |error: io::Error| format!("the picture cannot be read: {error}");
    let file = open(images, owner, name).map_err(gone)?;
    if !file.metadata().map_err(gone)?.is_file() {
        return Err("`picture` is not a file".to_owned());
    }
    let mut png = Vec::new();
    // One byte more says that it goes on.
    (file.take(MAX_BYTES + 1).read_to_end(&mut png)).map_err(gone)?;
    if png.len() as u64 > MAX_BYTES {
        return Err("the picture is too large to give an agent".to_owned());
    }
    if !png.starts_with(PNG) {
        return Err("`picture` is not a PNG".to_owned());
    }
    Ok(png)
}

/// Opens the file `name` of the mod `owner`, each folder from the one before.
#[cfg(all(unix, any(feature = "acp", feature = "chat", test)))]
fn open(images: &Path, owner: &str, name: &std::ffi::OsStr) -> io::Result<fs::File> {
    use rustix::fs::{Mode, OFlags, openat};
    let folder = folder(images, owner);
    let owner = folder.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let step = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let pages = openat(
        fs::File::open(images)?,
        "pages",
        step | OFlags::DIRECTORY,
        Mode::empty(),
    )?;
    let own = openat(pages, owner, step | OFlags::DIRECTORY, Mode::empty())?;
    // A pipe put there would hold the open until someone writes to it.
    Ok(openat(own, name, step | OFlags::NONBLOCK, Mode::empty())?.into())
}

/// No page is worked there yet, so there is no picture to read.
#[cfg(all(not(unix), any(feature = "acp", feature = "chat", test)))]
fn open(_: &Path, _: &str, _: &std::ffi::OsStr) -> io::Result<fs::File> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_mod_gives_only_its_own_pictures() {
        use std::os::unix::fs::symlink;
        let images = tempfile::tempdir().unwrap();
        let images = images.path();
        let own = keep(images, "browser#2", PNG).unwrap();
        let read = |owner: &str, path: &Path| read(images, owner, path.to_str().unwrap());
        assert_eq!(read("browser", &own).unwrap(), PNG);
        assert!(read("other", &own).is_err());
        let other = images.join("other.png");
        fs::write(&other, PNG).unwrap();
        let folder = folder(images, "browser");
        for path in [&other, &folder.join("../../other.png")] {
            assert!(read("browser", path).is_err());
        }
        // What its own programs could put there.
        symlink(&other, folder.join("link.png")).unwrap();
        fs::write(folder.join("words.png"), "secret").unwrap();
        fs::create_dir(folder.join("folder.png")).unwrap();
        for name in ["link.png", "words.png", "folder.png"] {
            assert!(read("browser", &folder.join(name)).is_err(), "{name}");
        }
        symlink(images, images.join("pages/linked")).unwrap();
        assert!(read("linked", &images.join("pages/linked/other.png")).is_err());
    }

    #[test]
    fn the_oldest_go() {
        let images = tempfile::tempdir().unwrap();
        let first = keep(images.path(), "browser", b"1").unwrap();
        for _ in 0..MOST {
            keep(images.path(), "browser", b"2").unwrap();
        }
        let kept = fs::read_dir(first.parent().unwrap()).unwrap().count();
        assert_eq!(kept, MOST);
        assert!(!first.exists());
    }
}
