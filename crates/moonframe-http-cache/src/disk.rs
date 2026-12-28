//! Answers on disk, a file each, in folders by server. The folder is the only
//! record of what is there, so nothing grows in memory and several apps can
//! share one.
//!
//! A file's modification time is when the server last said it holds.
//!
//! What servers answer is the user's alone: folders are made 0700 and files
//! 0600, whatever the umask. The files are not encrypted.

use {
    crate::{Found, Key, Store, call::hash},
    std::{
        fs,
        io::{self, Read as _, Write as _},
        path::{Path, PathBuf},
        sync::{Mutex, PoisonError},
        time::{Duration, Instant, SystemTime},
    },
};

/// An answer nobody asked for this long goes.
pub(crate) const UNUSED: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How often old files are looked for, at most, while answers are read or saved.
const PRUNE_EVERY: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    /// A larger answer is not kept.
    pub entry: u64,
    /// Those checked longest ago go once all of them take more.
    pub total: u64,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            entry: 4 * 1024 * 1024,
            total: 100 * 1024 * 1024,
        }
    }
}

pub struct Disk {
    root: PathBuf,
    bounds: Bounds,
    pruned: Mutex<Pruned>,
}

/// Since files were last looked through.
struct Pruned {
    at: Option<Instant>,
    written: u64,
}

impl Disk {
    /// Answers under `root`, a folder of this cache's own: it is made, or
    /// closed to other users if it was open to them.
    pub fn open(root: PathBuf, bounds: Bounds) -> io::Result<Self> {
        private(&root)?;
        let disk = Self {
            root,
            bounds,
            pruned: Mutex::new(Pruned {
                at: None,
                written: 0,
            }),
        };
        // What went unused since the last run, though nothing may be saved in
        // this one.
        if let Err(error) = disk.wrote(0) {
            tracing::warn!("http cache: cannot look for old answers: {error}");
        }
        Ok(disk)
    }

    /// `$XDG_CACHE_HOME/moonframe/http`, by default under `~/.cache`. `None`
    /// without a home folder: answers never go to a shared one.
    pub fn default_root() -> Option<PathBuf> {
        let absolute = |name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
        };
        absolute("XDG_CACHE_HOME")
            .or_else(|| absolute("HOME").map(|home| home.join(".cache")))
            .map(|cache| cache.join("moonframe").join("http"))
    }

    fn folder(&self, server: &str) -> PathBuf {
        self.root.join(hash(&["http-server", server]))
    }

    fn file(&self, server: &str, key: &Key) -> PathBuf {
        self.folder(server).join(format!("{}.json", key.as_str()))
    }

    /// Looks through the files when it is time to, or a tenth of the room was
    /// written since: cut to nine tenths, they then stay within it.
    fn wrote(&self, bytes: u64) -> io::Result<()> {
        let mut pruned = self.pruned.lock().unwrap_or_else(PoisonError::into_inner);
        pruned.written = pruned.written.saturating_add(bytes);
        let due = pruned.at.is_none_or(|at| at.elapsed() >= PRUNE_EVERY);
        if !due && pruned.written <= self.bounds.total / 10 {
            return Ok(());
        }
        *pruned = Pruned {
            at: Some(Instant::now()),
            written: 0,
        };
        self.prune()
    }

    fn prune(&self) -> io::Result<()> {
        let mut files = Vec::new();
        for folder in fs::read_dir(&self.root)? {
            let folder = folder?;
            if !folder.file_type()?.is_dir() {
                continue;
            }
            // Another app may drop a folder, or a file, while this looks.
            let Ok(entries) = fs::read_dir(folder.path()) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(about) = entry.metadata() else {
                    continue;
                };
                let saved = about.modified()?;
                if old(saved) {
                    gone(fs::remove_file(entry.path()))?;
                    continue;
                }
                files.push((saved, about.len(), entry.path()));
            }
        }
        let mut total: u64 = files.iter().map(|(_, bytes, _)| bytes).sum();
        if total <= self.bounds.total / 10 * 9 {
            return Ok(());
        }
        files.sort_unstable();
        for (_, bytes, path) in files {
            if total <= self.bounds.total / 10 * 9 {
                break;
            }
            gone(fs::remove_file(path))?;
            total -= bytes;
        }
        Ok(())
    }
}

impl Store for Disk {
    fn load(&self, server: &str, key: &Key) -> io::Result<Option<Found>> {
        let file = match fs::File::open(self.file(server, key)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let checked = file.metadata()?.modified()?;
        if old(checked) {
            self.remove(server, key)?;
            return Ok(None);
        }
        let mut bytes = Vec::new();
        file.take(self.bounds.entry + 1).read_to_end(&mut bytes)?;
        Ok((bytes.len() as u64 <= self.bounds.entry).then_some(Found { bytes, checked }))
    }

    fn save(&self, server: &str, key: &Key, bytes: &[u8]) -> io::Result<()> {
        let size = bytes.len() as u64;
        if size > self.bounds.entry {
            // Nor does the one it would have replaced still hold.
            return self.remove(server, key);
        }
        let folder = self.folder(server);
        private(&folder)?;
        // Made 0600, written aside and moved in, so no reader sees half of it.
        let mut part = tempfile::NamedTempFile::new_in(&folder)?;
        part.write_all(bytes)?;
        part.persist(self.file(server, key))
            .map_err(|failed| failed.error)?;
        self.wrote(size)
    }

    fn touch(&self, server: &str, key: &Key) -> io::Result<()> {
        let file = fs::File::options().write(true).open(self.file(server, key));
        gone(file.and_then(|file| file.set_modified(SystemTime::now())))?;
        self.wrote(0)
    }

    fn remove(&self, server: &str, key: &Key) -> io::Result<()> {
        gone(fs::remove_file(self.file(server, key)))
    }

    fn forget(&self, server: &str) -> io::Result<()> {
        gone(fs::remove_dir_all(self.folder(server)))
    }

    fn clear(&self) -> io::Result<()> {
        gone(fs::remove_dir_all(&self.root))?;
        private(&self.root)
    }
}

/// Whether an answer last checked at `checked` has gone unused too long.
fn old(checked: SystemTime) -> bool {
    SystemTime::now()
        .duration_since(checked)
        .is_ok_and(|age| age >= UNUSED)
}

/// Fine when it was not there.
fn gone(removed: io::Result<()>) -> io::Result<()> {
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Makes `folder`, for this user alone.
fn private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)?;
    let about = fs::symlink_metadata(folder)?;
    if !about.is_dir() {
        return Err(io::Error::other(format!(
            "{} is a link, not a folder",
            folder.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if about.permissions().mode() & 0o077 != 0 {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}
