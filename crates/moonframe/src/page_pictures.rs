//! The pictures `app:page` takes of a mod's pages: PNGs in the image cache,
//! where its `ui.image` shows them, in a folder for each mod. An agent is
//! given one only of the mod it asked (`Capture::read`).
//!
//! A mod may have a program that writes in the image cache, so its folder is
//! opened step by step, never through a link ([`dir`]), and pictures are
//! written, read and removed in the folder that opened.

use std::{
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime},
};

/// The newest pictures across every page of one mod.
const MOST: usize = 50;
/// How long one is kept at most, once another is taken.
const AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// Largest one an agent is given.
#[cfg(any(feature = "acp", feature = "chat", test))]
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// How a PNG starts.
#[cfg(any(feature = "acp", feature = "chat", test))]
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The file is for display. Only the host retains proof of what it wrote,
/// separate from the writable cache. Both hashes run off the UI thread.
#[derive(Clone)]
pub(crate) struct Capture {
    pub(crate) path: PathBuf,
    #[cfg(any(feature = "acp", feature = "chat", test))]
    digest: [u8; 32],
}

pub(crate) fn capture(
    images: &Path,
    owner: &str,
    png: &[u8],
) -> io::Result<(Capture, Vec<PathBuf>)> {
    let (path, expired) = keep(images, owner, png)?;
    let shot = Capture {
        path,
        #[cfg(any(feature = "acp", feature = "chat", test))]
        digest: digest(png),
    };
    Ok((shot, expired))
}

#[cfg(any(feature = "acp", feature = "chat", test))]
fn digest(png: &[u8]) -> [u8; 32] {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(png).into()
}

#[cfg(any(feature = "acp", feature = "chat", test))]
impl Capture {
    pub(crate) fn read(&self, images: &Path, owner: &str) -> Result<Vec<u8>, String> {
        let bytes = read(images, owner, &self.path)?;
        if digest(&bytes) != self.digest {
            return Err("the picture changed since it was taken".into());
        }
        Ok(bytes)
    }
}

/// Captures actually delivered in this app, scoped to the tool owner's
/// current load. A new mod with the same name inherits no pictures.
#[cfg(any(feature = "acp", feature = "chat"))]
#[derive(Default)]
pub(crate) struct Pictures(std::collections::HashMap<String, Published>);

#[cfg(any(feature = "acp", feature = "chat"))]
struct Published {
    access: moonframe_core::PageAccess,
    recent: std::collections::VecDeque<Capture>,
}

#[cfg(any(feature = "acp", feature = "chat"))]
impl Pictures {
    pub(crate) fn publish(&mut self, access: moonframe_core::PageAccess, capture: Capture) {
        let key = access.owner.clone();
        if self.0.get(&key).is_some_and(|old| old.access != access) {
            self.0.remove(&key);
        }
        let published = self.0.entry(key).or_insert_with(|| Published {
            access,
            recent: Default::default(),
        });
        if published.recent.len() == MOST {
            published.recent.pop_front();
        }
        published.recent.push_back(capture);
    }

    pub(crate) fn find(&self, access: &moonframe_core::PageAccess, path: &str) -> Option<Capture> {
        let published = self.0.get(&access.owner)?;
        if &published.access != access {
            return None;
        }
        published
            .recent
            .iter()
            .find(|picture| picture.path == Path::new(path))
            .cloned()
    }
}

/// Where the pictures of the mod `owner` are, whose name is a folder's.
fn folder(images: &Path, owner: &str) -> PathBuf {
    images.join("pages").join(owner)
}

/// Keeps `png` for the mod `owner`, and lets go of its oldest.
fn keep(images: &Path, owner: &str, png: &[u8]) -> io::Result<(PathBuf, Vec<PathBuf>)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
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
    let root = folder(images, owner);
    let mut expired = Vec::new();
    dir::write(images, owner, &name, png, |names| {
        let remove = gone(names, since);
        // At most MOST previous captures could still be in use. Bound the
        // reply even if another program filled the folder.
        expired.extend(remove.iter().rev().take(MOST).map(|old| root.join(old)));
        remove
    })?;
    Ok((root.join(name), expired))
}

/// Which of the files `names` go as another is kept at `now`: only pictures,
/// by what [`keep`] called them.
fn gone(names: Vec<String>, now: Duration) -> Vec<String> {
    let mut kept: Vec<(u128, u32, u64, String)> = names
        .into_iter()
        .filter_map(|name| {
            let (at, rest) = name.strip_suffix(".png")?.split_once('-')?;
            let (pid, next) = rest.split_once('-')?;
            if at.len() != 13
                || ![at, pid, next]
                    .iter()
                    .all(|s| s.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
            // Within one millisecond the same process can write both 2 and 10.
            Some((
                at.parse().ok()?,
                pid.parse().ok()?,
                next.parse().ok()?,
                name,
            ))
        })
        .collect();
    kept.sort();
    let many = kept.len().saturating_sub(MOST);
    let old = now.saturating_sub(AGE).as_millis();
    (kept.into_iter().enumerate())
        .filter(|(index, (at, ..))| *index < many || *at < old)
        .map(|(_, (.., name))| name)
        .collect()
}

#[cfg(unix)]
mod dir {
    use {
        rustix::fs::{AtFlags, Dir, Mode, OFlags, mkdirat, openat, unlinkat},
        std::{
            fs::{self, File},
            io::{self, Write as _},
            path::{Component, Path},
        },
    };

    const STEP: OFlags = OFlags::RDONLY
        .union(OFlags::CLOEXEC)
        .union(OFlags::NOFOLLOW);

    /// The folder of the mod `owner`, each one opened from the one before.
    fn open(images: &Path, owner: &str, make: bool) -> io::Result<File> {
        let mut parts = Path::new(owner).components();
        let (Some(Component::Normal(owner)), None) = (parts.next(), parts.next()) else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        if make {
            fs::create_dir_all(images)?;
        }
        let mut at = File::open(images)?;
        for name in ["pages".as_ref(), owner] {
            if make {
                match mkdirat(&at, name, Mode::RWXU) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => {},
                    Err(error) => return Err(error.into()),
                }
            }
            at = openat(&at, name, STEP | OFlags::DIRECTORY, Mode::empty())?.into();
        }
        Ok(at)
    }

    /// Writes the new file `name`, then removes those `gone` picks.
    pub(super) fn write(
        images: &Path,
        owner: &str,
        name: &str,
        bytes: &[u8],
        gone: impl FnOnce(Vec<String>) -> Vec<String>,
    ) -> io::Result<()> {
        let folder = open(images, owner, true)?;
        let new = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC;
        let mut file = File::from(openat(&folder, name, new, Mode::RUSR | Mode::WUSR)?);
        file.write_all(bytes)?;
        let names = Dir::read_from(&folder)?
            .filter_map(|entry| Some(entry.ok()?.file_name().to_str().ok()?.to_owned()))
            .collect();
        for name in gone(names) {
            // Another copy of the app may have done it already.
            let _ = unlinkat(&folder, name, AtFlags::empty());
        }
        Ok(())
    }

    #[cfg(any(feature = "acp", feature = "chat", test))]
    pub(super) fn read(images: &Path, owner: &str, name: &std::ffi::OsStr) -> io::Result<File> {
        let folder = open(images, owner, false)?;
        // A pipe put there would hold the open until someone writes to it.
        Ok(openat(&folder, name, STEP | OFlags::NONBLOCK, Mode::empty())?.into())
    }
}

/// No page is worked there yet, so there are no pictures.
#[cfg(not(unix))]
mod dir {
    use std::{fs::File, io, path::Path};

    pub(super) fn write(
        _: &Path,
        _: &str,
        _: &str,
        _: &[u8],
        _: impl FnOnce(Vec<String>) -> Vec<String>,
    ) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    #[cfg(any(feature = "acp", feature = "chat", test))]
    pub(super) fn read(_: &Path, _: &str, _: &std::ffi::OsStr) -> io::Result<File> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// The picture at `path`, if it is one of the mod `owner`'s, which
/// names it: only a PNG is read.
#[cfg(any(feature = "acp", feature = "chat", test))]
fn read(images: &Path, owner: &str, path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let name = path
        .file_name()
        .filter(|_| path.parent() == Some(&folder(images, owner)))
        .ok_or("`picture` is not one `app:page` took for this mod")?;
    let gone = |error: io::Error| format!("the picture cannot be read: {error}");
    let file = dir::read(images, owner, name).map_err(gone)?;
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::fs;

    #[cfg(unix)]
    #[test]
    fn a_mod_gives_only_its_own_pictures() {
        use std::os::unix::fs::symlink;
        let images = tempfile::tempdir().unwrap();
        let images = images.path();
        let (own, _) = keep(images, "browser", PNG).unwrap();
        let read = |owner: &str, path: &Path| read(images, owner, path);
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

    #[cfg(unix)]
    #[test]
    fn a_replaced_capture_cannot_be_sent_even_if_it_is_a_png() {
        let images = tempfile::tempdir().unwrap();
        let (shot, _) = capture(images.path(), "browser", PNG).unwrap();
        assert_eq!(shot.read(images.path(), "browser").unwrap(), PNG);
        assert!(shot.read(images.path(), "other").is_err());
        fs::write(&shot.path, [PNG, b"other content"].concat()).unwrap();
        assert!(
            shot.read(images.path(), "browser")
                .unwrap_err()
                .contains("changed")
        );
    }

    #[cfg(all(unix, any(feature = "acp", feature = "chat")))]
    #[test]
    fn only_published_captures_of_the_running_mod_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("main.luau"),
            "return mod { view = function() return ui.text 'ok' end }",
        )
        .unwrap();
        let mut ws = moonframe_core::Workspace::open(dir.path().to_owned(), false);
        let owner = moonframe_core::SHELL;
        let (shot, _) = capture(dir.path(), owner, PNG).unwrap();
        let path = shot.path.to_str().unwrap().to_owned();
        let mut pictures = Pictures::default();
        let access = || ws.page_access(owner).unwrap();
        assert!(pictures.find(&access(), &path).is_none());
        pictures.publish(access(), shot);
        assert!(pictures.find(&access(), &path).is_some());
        ws.reload();
        assert!(
            pictures
                .find(&ws.page_access(owner).unwrap(), &path)
                .is_none()
        );
    }

    /// A link in place of a folder has nothing written, or removed, past it.
    #[cfg(unix)]
    #[test]
    fn nothing_is_kept_through_a_link() {
        use std::os::unix::fs::symlink;
        let (images, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let old = home.path().join("0000000000001-1-1.png");
        fs::write(&old, "theirs").unwrap();
        fs::create_dir(images.path().join("pages")).unwrap();
        symlink(home.path(), images.path().join("pages/browser")).unwrap();
        assert!(keep(images.path(), "browser", PNG).is_err());
        fs::remove_dir_all(images.path().join("pages")).unwrap();
        symlink(home.path(), images.path().join("pages")).unwrap();
        assert!(keep(images.path(), "browser", PNG).is_err());
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
        assert!(old.exists());
        for owner in ["..", "a/b", "/", ""] {
            assert!(keep(home.path(), owner, PNG).is_err(), "{owner}");
        }
    }

    #[test]
    fn only_old_pictures_go() {
        let day = AGE.as_millis();
        let now = Duration::from_millis(1_800_000_000_000);
        let named = |at: u128| format!("{at:013}-7-1.png");
        let (old, new) = (
            named(now.as_millis() - day - 1),
            named(now.as_millis() - day),
        );
        let names = vec![
            old.clone(),
            new,
            "authorized_keys".into(),
            "1-notes.png".into(),
            "0000000000001-7-1-2.png".into(),
        ];
        assert_eq!(gone(names, now), [old]);
    }

    #[test]
    fn pictures_in_one_millisecond_follow_capture_order() {
        let now = Duration::from_millis(1_800_000_000_000);
        let named = |next: usize| format!("{}-7-{next}.png", now.as_millis());
        let names = (2..=MOST + 2).rev().map(named).collect();
        assert_eq!(gone(names, now), [named(2)]);
    }

    #[cfg(unix)]
    #[test]
    fn the_oldest_go() {
        let images = tempfile::tempdir().unwrap();
        let (first, _) = keep(images.path(), "browser", b"1").unwrap();
        for _ in 1..MOST {
            assert!(keep(images.path(), "browser", b"2").unwrap().1.is_empty());
        }
        let (_, expired) = keep(images.path(), "browser", b"3").unwrap();
        let kept = fs::read_dir(first.parent().unwrap()).unwrap().count();
        assert_eq!(kept, MOST);
        assert!(!first.exists());
        assert_eq!(expired, [first]);
    }
}
