//! How much disk space files take, and how that reads. It walks folders, so
//! it is never called on the main thread.

use std::{
    ffi::OsString,
    fs::{self, Metadata},
    path::{Path, PathBuf},
};

/// What `path`, a file or a folder with all in it, takes on the disk, in
/// bytes; nothing where there is none. A link counts as itself, except
/// `path`: what it leads to in a folder is not that folder's.
pub fn used(path: &Path) -> u64 {
    let Ok(about) = fs::metadata(path) else {
        return 0;
    };
    let mut total = taken(&about);
    let mut folders = Vec::new();
    if about.is_dir() {
        folders.push(path.to_owned());
    }
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(about) = entry.metadata() else {
                continue;
            };
            total += taken(&about);
            if about.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    total
}

/// The blocks it has, which is more than a small file's length and less than
/// a sparse one's.
#[cfg(unix)]
fn taken(about: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(about) * 512
}

#[cfg(not(unix))]
fn taken(about: &Metadata) -> u64 {
    if about.is_dir() {
        0
    } else {
        about.len()
    }
}

/// An SQLite database's files: its own, and those beside it while it is open.
pub fn database(file: &Path) -> [PathBuf; 3] {
    ["", "-wal", "-shm"].map(|end| {
        let mut name = OsString::from(file);
        name.push(end);
        PathBuf::from(name)
    })
}

/// `bytes` for people, in the units the Finder counts in: `1.2 MB`.
pub fn in_words(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes == 0 {
        return "None".to_owned();
    }
    if bytes < 1000 {
        return "Under 1 KB".to_owned();
    }
    // In tenths of a unit, rounded, so 999.96 KB is 1 MB.
    let (mut unit, mut tenths) = (0, bytes.saturating_add(50) / 100);
    let mut size = 1000_u64;
    while tenths >= 10_000 && unit + 1 < UNITS.len() {
        unit += 1;
        size *= 1000;
        tenths = bytes.saturating_add(size / 20) / (size / 10);
    }
    let (whole, tenth) = (tenths / 10, tenths % 10);
    // Tenths of what is large, or of a kilobyte, say nothing.
    if whole >= 100 || unit == 0 || tenth == 0 {
        let whole = if tenth >= 5 {
            whole + 1
        } else {
            whole
        };
        return format!("{whole} {}", UNITS[unit]);
    }
    format!("{whole}.{tenth} {}", UNITS[unit])
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_the_finder_says_them() {
        let said = |bytes| in_words(bytes);
        assert_eq!(said(0), "None");
        assert_eq!(said(999), "Under 1 KB");
        assert_eq!(said(4096), "4 KB");
        assert_eq!(said(999_960), "1 MB");
        assert_eq!(said(1_250_000), "1.3 MB");
        assert_eq!(said(340_400_000), "340 MB");
        assert_eq!(said(4_200_000_000), "4.2 GB");
        assert_eq!(said(u64::MAX), "18446744 TB");
    }

    #[test]
    fn a_folder_counts_all_in_it_once() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("plugin");
        fs::create_dir_all(folder.join("mods/one")).unwrap();
        let bare = used(&folder);
        fs::write(folder.join("mods/one/main.luau"), vec![b'a'; 100_000]).unwrap();
        let full = used(&folder);
        assert!(full >= bare + 100_000, "{full}");
        assert_eq!(used(&dir.path().join("gone")), 0);

        // What a link leads to is another's, and a loop of them ends.
        #[cfg(unix)]
        {
            let other = dir.path().join("other");
            fs::write(&other, vec![b'a'; 500_000]).unwrap();
            std::os::unix::fs::symlink(&other, folder.join("other")).unwrap();
            std::os::unix::fs::symlink(&folder, folder.join("again")).unwrap();
            assert!(used(&folder) < full + 100_000);
            // The folder itself may be one, as a linked plugin's is.
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&folder, &link).unwrap();
            assert_eq!(used(&link), used(&folder));
        }
    }

    #[test]
    fn a_database_has_its_files_beside_it() {
        let files = database(Path::new("/a/kept.sqlite"));
        assert_eq!(files[1], Path::new("/a/kept.sqlite-wal"));
    }
}
