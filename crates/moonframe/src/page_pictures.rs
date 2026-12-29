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
const MAX_BYTES: u64 = 8 * 1024 * 1024;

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

/// The picture at `path`, if it is one of the mod `owner`'s.
pub(crate) fn read(images: &Path, owner: &str, path: &str) -> Result<Vec<u8>, String> {
    let path = Path::new(path);
    if path.parent() != Some(&folder(images, owner)) {
        return Err("`picture` is not one `app:page` took for this mod".to_owned());
    }
    let gone = |error: io::Error| format!("the picture cannot be read: {error}");
    let found = fs::symlink_metadata(path).map_err(gone)?;
    if !found.is_file() || found.len() > MAX_BYTES {
        return Err("the picture is too large to give an agent".to_owned());
    }
    fs::read(path).map_err(gone)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_mod_gives_only_its_own_pictures() {
        let images = tempfile::tempdir().unwrap();
        let images = images.path();
        let own = keep(images, "browser#2", b"png").unwrap();
        let own = own.to_str().unwrap();
        assert_eq!(read(images, "browser", own).unwrap(), b"png");
        assert!(read(images, "other", own).is_err());
        fs::write(images.join("secret.png"), b"no").unwrap();
        let folder = folder(images, "browser");
        for path in [images.join("secret.png"), folder.join("../../secret.png")] {
            assert!(read(images, "browser", path.to_str().unwrap()).is_err());
        }
        #[cfg(unix)]
        {
            let link = folder.join("link.png");
            std::os::unix::fs::symlink(images.join("secret.png"), &link).unwrap();
            assert!(read(images, "browser", link.to_str().unwrap()).is_err());
        }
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
