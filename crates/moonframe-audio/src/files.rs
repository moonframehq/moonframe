//! Race-free path confinement and atomic WAV file persistence for the `audio` provider.
//!
//! On Unix, both `open` and `save` walk every component from `/` with
//! `O_NOFOLLOW` via `rustix::fs::openat` and perform all reads, temp-file
//! creation, and `renameat` against the opened descriptor so a concurrent
//! symlink swap cannot redirect I/O outside `[settings] folders`.

use {
    moonframe_core::Data,
    moonframe_providers::to_json,
    serde_json::Value,
    std::{
        fs,
        path::{Path, PathBuf},
    },
};

/// Uniform error for open failures so `open` cannot act as an existence oracle.
pub(crate) const OPEN_FAILED: &str = "Could not open WAV file";
/// Uniform error for save path failures so `save` cannot probe folder or target existence.
pub(crate) const SAVE_FAILED: &str = "Could not save WAV file";
/// Maximum WAV file size accepted by `open` (256 MiB, ~22 min stereo 48 kHz 32-bit float).
pub(crate) const MAX_WAV_OPEN_BYTES: u64 = 256 * 1024 * 1024;

pub(crate) fn read_allowed_folders(settings: &Data) -> Vec<PathBuf> {
    let json = to_json(settings);
    let Some(list) = json.get("folders").and_then(Value::as_array) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(Value::as_str)
        .filter_map(|raw| expand_tilde(raw).canonicalize().ok())
        .filter(|path| path.is_dir())
        .collect()
}

fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    match (trimmed.strip_prefix('~'), std::env::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        },
        _ => PathBuf::from(trimmed),
    }
}

fn has_wav_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
}

fn within_allowed(path: &Path, roots: &[PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root))
}

/// Validates `raw` against `roots`, opens the canonical target component-by-component
/// without following symlinks, verifies it is a regular file within `limit`, and reads it.
pub(crate) fn open_wav(
    raw: &str,
    roots: &[PathBuf],
    limit: u64,
) -> Result<(PathBuf, Vec<u8>), String> {
    if roots.is_empty() {
        return Err(OPEN_FAILED.into());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(OPEN_FAILED.into());
    }
    let path = expand_tilde(trimmed);
    if !path.is_absolute() || !has_wav_extension(&path) {
        return Err(OPEN_FAILED.into());
    }
    // Reject symlinks directly so a link inside an allowed folder cannot reach out.
    let meta = fs::symlink_metadata(&path).map_err(|_| OPEN_FAILED.to_owned())?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > limit {
        return Err(OPEN_FAILED.into());
    }
    let canonical = path.canonicalize().map_err(|_| OPEN_FAILED.to_owned())?;
    if !within_allowed(&canonical, roots) || !has_wav_extension(&canonical) {
        return Err(OPEN_FAILED.into());
    }
    let bytes = open_and_read_exact(&canonical, limit)?;
    Ok((canonical, bytes))
}

/// A validated save destination bound to an opened parent directory descriptor.
pub(crate) struct SaveTarget {
    #[cfg(unix)]
    dir: std::os::fd::OwnedFd,
    #[cfg(unix)]
    file_name: String,
    target_path: PathBuf,
}

impl SaveTarget {
    pub(crate) fn into_path(self) -> PathBuf {
        self.target_path
    }

    pub(crate) fn write_atomic(&self, bytes: &[u8]) -> Result<(), String> {
        write_exact(self, bytes)
    }
}

/// Validates a save destination against `roots` and binds it to the opened parent
/// directory handle so a concurrent symlink swap cannot redirect the write.
pub(crate) fn prepare_save(raw: &str, roots: &[PathBuf]) -> Result<SaveTarget, String> {
    if roots.is_empty() {
        return Err(SAVE_FAILED.into());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SAVE_FAILED.into());
    }
    let mut path = expand_tilde(trimmed);
    if !path.is_absolute() {
        return Err(SAVE_FAILED.into());
    }
    if path.extension().is_none() {
        path.set_extension("wav");
    } else if !has_wav_extension(&path) {
        return Err(SAVE_FAILED.into());
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty() && *name != "." && *name != "..")
        .ok_or_else(|| SAVE_FAILED.to_owned())?
        .to_owned();
    let parent = path.parent().ok_or_else(|| SAVE_FAILED.to_owned())?;
    let canonical_parent = parent.canonicalize().map_err(|_| SAVE_FAILED.to_owned())?;
    if !within_allowed(&canonical_parent, roots) {
        return Err(SAVE_FAILED.into());
    }
    bind_save_target(&canonical_parent, file_name)
}

/// How an intermediate directory is opened: to traverse it without requiring read permission.
#[cfg(any(target_os = "linux", target_os = "android"))]
const SEARCH: rustix::fs::OFlags = rustix::fs::OFlags::PATH;
#[cfg(target_vendor = "apple")]
const SEARCH: rustix::fs::OFlags = rustix::fs::OFlags::from_bits_retain(libc::O_SEARCH as u32);
#[cfg(all(
    unix,
    not(any(target_os = "linux", target_os = "android", target_vendor = "apple"))
))]
const SEARCH: rustix::fs::OFlags = rustix::fs::OFlags::RDONLY;

#[cfg(unix)]
fn open_dir_no_follow(canonical_dir: &Path) -> std::io::Result<std::os::fd::OwnedFd> {
    use {
        rustix::fs::{Mode, OFlags, open, openat},
        std::path::Component,
    };
    let search = SEARCH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mut at = open("/", search, Mode::empty())?;
    for part in canonical_dir.components() {
        if let Component::Normal(name) = part {
            at = openat(&at, name, search | OFlags::NOFOLLOW, Mode::empty())?;
        }
    }
    Ok(at)
}

#[cfg(unix)]
fn open_and_read_exact(canonical: &Path, limit: u64) -> Result<Vec<u8>, String> {
    use {
        rustix::fs::{FileType, Mode, OFlags, fcntl_setfl, fstat, open, openat},
        std::{io::Read as _, path::Component},
    };
    let names: Vec<&std::ffi::OsStr> = canonical
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect();
    if names.is_empty() {
        return Err(OPEN_FAILED.into());
    }
    let search = SEARCH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mut at = open("/", search, Mode::empty()).map_err(|_| OPEN_FAILED.to_owned())?;
    for (index, name) in names.iter().enumerate() {
        let last = index + 1 == names.len();
        let flags = if last {
            // Non-blocking so a FIFO cannot stall the open before `fstat` rejects it.
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK
        } else {
            search | OFlags::NOFOLLOW
        };
        at = openat(&at, *name, flags, Mode::empty()).map_err(|_| OPEN_FAILED.to_owned())?;
    }
    let stat = fstat(&at).map_err(|_| OPEN_FAILED.to_owned())?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(OPEN_FAILED.into());
    }
    let Ok(file_size) = u64::try_from(stat.st_size) else {
        return Err(OPEN_FAILED.into());
    };
    if file_size > limit {
        return Err(OPEN_FAILED.into());
    }
    fcntl_setfl(&at, OFlags::empty()).map_err(|_| OPEN_FAILED.to_owned())?;
    let file = fs::File::from(at);
    let cap = usize::try_from(file_size).unwrap_or(0);
    let mut bytes = Vec::with_capacity(cap);
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| OPEN_FAILED.to_owned())?;
    if bytes.len() as u64 > limit {
        return Err(OPEN_FAILED.into());
    }
    Ok(bytes)
}

#[cfg(unix)]
fn check_regular_or_missing(
    dir: &std::os::fd::OwnedFd,
    file_name: &str,
) -> Result<Option<rustix::fs::Mode>, String> {
    use rustix::fs::{AtFlags, FileType, Mode, statat};
    match statat(dir, file_name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => {
            if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
                return Err(SAVE_FAILED.into());
            }
            Ok(Some(Mode::from_raw_mode(stat.st_mode & 0o777)))
        },
        Err(rustix::io::Errno::NOENT) => Ok(None),
        Err(_) => Err(SAVE_FAILED.into()),
    }
}

#[cfg(unix)]
fn bind_save_target(canonical_parent: &Path, file_name: String) -> Result<SaveTarget, String> {
    let dir = open_dir_no_follow(canonical_parent).map_err(|_| SAVE_FAILED.to_owned())?;
    check_regular_or_missing(&dir, &file_name)?;
    let target_path = canonical_parent.join(&file_name);
    Ok(SaveTarget {
        dir,
        file_name,
        target_path,
    })
}

#[cfg(unix)]
fn write_exact(target: &SaveTarget, bytes: &[u8]) -> Result<(), String> {
    use {
        rustix::fs::{AtFlags, Mode, OFlags, fchmod, openat, renameat, unlinkat},
        std::{
            io::Write as _,
            sync::atomic::{AtomicU64, Ordering},
        },
    };
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let existing_mode = check_regular_or_missing(&target.dir, &target.file_name)?;
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let mut created = None;
    for _ in 0..8 {
        let candidate = format!(
            ".moonframe-audio-{}-{}.wav",
            std::process::id(),
            TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        );
        match openat(&target.dir, &candidate, flags, Mode::from_raw_mode(0o600)) {
            Ok(fd) => {
                created = Some((candidate, fd));
                break;
            },
            Err(rustix::io::Errno::EXIST) => continue,
            Err(_) => return Err(SAVE_FAILED.into()),
        }
    }
    let Some((tmp_name, fd)) = created else {
        return Err(SAVE_FAILED.into());
    };
    let result = (|| -> Result<(), String> {
        let mut file = fs::File::from(fd);
        file.write_all(bytes).map_err(|_| SAVE_FAILED.to_owned())?;
        file.sync_data().map_err(|_| SAVE_FAILED.to_owned())?;
        // Re-check destination inside the pinned directory fd and preserve existing mode.
        let final_mode =
            check_regular_or_missing(&target.dir, &target.file_name)?.or(existing_mode);
        if let Some(mode) = final_mode {
            fchmod(&file, mode).map_err(|_| SAVE_FAILED.to_owned())?;
        }
        renameat(&target.dir, &tmp_name, &target.dir, &target.file_name)
            .map_err(|_| SAVE_FAILED.to_owned())?;
        Ok(())
    })();
    if result.is_err() {
        let _ = unlinkat(&target.dir, &tmp_name, AtFlags::empty());
    }
    result
}

#[cfg(not(unix))]
fn open_and_read_exact(_canonical: &Path, _limit: u64) -> Result<Vec<u8>, String> {
    Err(OPEN_FAILED.into())
}

#[cfg(not(unix))]
fn bind_save_target(_canonical_parent: &Path, _file_name: String) -> Result<SaveTarget, String> {
    Err(SAVE_FAILED.into())
}

#[cfg(not(unix))]
fn write_exact(_target: &SaveTarget, _bytes: &[u8]) -> Result<(), String> {
    Err(SAVE_FAILED.into())
}
