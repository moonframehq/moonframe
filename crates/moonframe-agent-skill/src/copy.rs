//! One copy of the skill: whether it is there and still the app's, and
//! putting it there or taking it away as a whole.

use {
    sha2::{Digest as _, Sha256},
    std::{
        fs,
        io::{self, ErrorKind},
        path::{Path, PathBuf},
    },
};

/// Kept in each copy: the version it is from, and a digest of its files as
/// the app wrote them, which tells an edited copy.
const MARK: &str = ".installed-by-app";
/// The Finder leaves these in any folder it shows.
const IGNORED: &str = ".DS_Store";

/// What is in the place of a copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    Missing,
    /// The app's, as it wrote it, from this version.
    Installed(String),
    /// Edited, or never the app's.
    Yours,
}

/// The files of `folder` with their text, by path. Anything but plain files
/// and folders, such as a link, is an error: the app writes none.
fn files(folder: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    let mut found = Vec::new();
    let mut left = vec![(folder.to_owned(), String::new())];
    while let Some((dir, prefix)) = left.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == IGNORED || (prefix.is_empty() && name == MARK) {
                continue;
            }
            let relative = format!("{prefix}{name}");
            let kind = entry.file_type()?;
            if kind.is_dir() {
                left.push((entry.path(), format!("{relative}/")));
            } else if kind.is_file() {
                found.push((relative, fs::read(entry.path())?));
            } else {
                return Err(io::Error::other(format!("{relative} is not a file")));
            }
        }
    }
    found.sort();
    Ok(found)
}

fn digest(files: &[(String, Vec<u8>)]) -> String {
    let mut hash = Sha256::new();
    for (path, text) in files {
        for part in [path.as_bytes(), text] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
    }
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn find(target: &Path) -> Found {
    // A link is the user's own arrangement, wherever it leads.
    match fs::symlink_metadata(target) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Found::Missing,
        Ok(meta) if meta.is_dir() => {},
        _ => return Found::Yours,
    }
    let Ok(mark) = fs::read_to_string(target.join(MARK)) else {
        return Found::Yours;
    };
    let Some((version, wrote)) = mark.trim().split_once(' ') else {
        return Found::Yours;
    };
    match files(target) {
        Ok(files) if digest(&files) == wrote => Found::Installed(version.to_owned()),
        _ => Found::Yours,
    }
}

/// Puts the skill in `source` at `target`, over a copy of the app's but
/// never over another. It is written beside, then moved in whole.
pub(crate) fn install(source: &Path, target: &Path, version: &str) -> Result<(), String> {
    if find(target) == Found::Yours {
        return Err(yours(target));
    }
    let problem = |error: io::Error| format!("{}: {error}", target.display());
    let files = files(source).map_err(|error| format!("{}: {error}", source.display()))?;
    let fresh = beside(target, "new")?;
    let write = || -> io::Result<()> {
        for (path, text) in &files {
            let path = fresh.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, text)?;
        }
        fs::write(fresh.join(MARK), format!("{version} {}\n", digest(&files)))
    };
    let done = write()
        .map_err(problem)
        .and_then(|()| take(target))
        .and_then(|()| fs::rename(&fresh, target).map_err(problem));
    if done.is_err() {
        let _ = fs::remove_dir_all(&fresh);
    }
    done
}

/// Takes away the app's copy at `target`, never another.
pub(crate) fn remove(target: &Path) -> Result<(), String> {
    if find(target) == Found::Yours {
        return Err(yours(target));
    }
    take(target)
}

/// Moves what is at `target` aside before it is deleted, so an agent never
/// reads half of it.
fn take(target: &Path) -> Result<(), String> {
    let old = beside(target, "old")?;
    match fs::rename(target, &old) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", target.display())),
        Ok(()) => fs::remove_dir_all(&old).map_err(|error| format!("{}: {error}", old.display())),
    }
}

fn yours(target: &Path) -> String {
    format!(
        "{} was changed or is not the app's, so it is left alone",
        target.display()
    )
}

/// A name beside `target` that nothing has, for this process alone.
fn beside(target: &Path, what: &str) -> Result<PathBuf, String> {
    let name = target
        .file_name()
        .ok_or_else(|| format!("{} has no name", target.display()))?;
    let path = target.with_file_name(format!(
        ".{}.{what}-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    match fs::remove_dir_all(&path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(format!("{}: {error}", path.display()))
        },
        _ => Ok(path),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "copy/tests.rs"]
mod tests;
