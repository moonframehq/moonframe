//! Watch folders: each `.torrent` that lands in one is added with that
//! folder's save path, category and start choice, then renamed (`.added`,
//! or `.invalid` when it could not be added) rather than deleted.

use {
    serde_json::Value,
    std::{
        fs,
        path::{Path, PathBuf},
        time::{Duration, SystemTime},
    },
};

/// How long a file must sit unchanged, so one still being written waits.
const SETTLED: Duration = Duration::from_secs(2);
/// The most files taken from one folder in one look.
const BATCH: usize = 20;
/// The largest .torrent read, as for any add: real ones are kilobytes.
const LIMIT: u64 = 16 * 1024 * 1024;

/// Whether `file` is too large to be a .torrent, and is not read.
pub(crate) fn too_large(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|m| m.len() > LIMIT)
}

/// The `.torrent` files in `folder` ready to add, leaving out those that
/// `waiting` holds: files that failed for now never take the batch's
/// places from the ones after them.
pub(crate) fn ready(folder: &Value, waiting: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let Some(path) = folder["path"].as_str() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(path) else {
        return Vec::new();
    };
    let now = SystemTime::now();
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| {
            entry
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
        })
        .filter(|entry| {
            entry.metadata().is_ok_and(|m| {
                m.is_file()
                    && m.modified()
                        .ok()
                        .and_then(|at| now.duration_since(at).ok())
                        .is_some_and(|age| age >= SETTLED)
            })
        })
        .map(|entry| entry.path())
        .filter(|path| !waiting(path))
        .collect();
    files.sort();
    files.truncate(BATCH);
    files
}

/// Rename `file` to say it was added, or could not be, never over another.
pub(crate) fn mark(file: &Path, added: bool) -> Result<PathBuf, String> {
    let suffix = if added {
        "added"
    } else {
        "invalid"
    };
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    for n in 0..100 {
        let next = if n == 0 {
            format!("{name}.{suffix}")
        } else {
            format!("{name}.{n}.{suffix}")
        };
        let target = file.with_file_name(next);
        if !target.exists() {
            fs::rename(file, &target).map_err(|e| e.to_string())?;
            return Ok(target);
        }
    }
    Err(format!("{} could not be renamed", file.display()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        super::{mark, ready},
        serde_json::json,
        std::{
            fs,
            time::{Duration, SystemTime},
        },
    };

    #[test]
    fn settled_torrents_are_taken_and_renamed_never_over_another() {
        let dir = std::env::temp_dir().join(format!("riptide-watch-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = SystemTime::now() - Duration::from_secs(60);
        for name in ["a.torrent", "b.TORRENT", "c.txt", "a.torrent.added"] {
            let file = fs::File::create(dir.join(name)).unwrap();
            file.set_modified(old).unwrap();
        }
        fs::write(dir.join("fresh.torrent"), b"").unwrap();
        let folder = json!({"path": dir.display().to_string()});
        let found = ready(&folder, |_| false);
        assert_eq!(found, [dir.join("a.torrent"), dir.join("b.TORRENT")]);
        assert_eq!(
            mark(&found[0], true).unwrap(),
            dir.join("a.torrent.1.added")
        );
        assert_eq!(
            mark(&found[1], false).unwrap(),
            dir.join("b.TORRENT.invalid")
        );
        assert!(ready(&folder, |_| false).is_empty());
        // Files waiting to be tried again leave their places to others.
        for n in 0..25 {
            let file = fs::File::create(dir.join(format!("{n:02}.torrent"))).unwrap();
            file.set_modified(old).unwrap();
        }
        let waiting = |path: &std::path::Path| path.file_name().is_some_and(|n| n < "20");
        let next = ready(&folder, waiting);
        assert_eq!(next.len(), 5);
        assert_eq!(next[0], dir.join("20.torrent"));
        fs::remove_dir_all(dir).unwrap();
    }
}
