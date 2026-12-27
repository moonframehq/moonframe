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
///
/// Like [`remove`] and [`recover`], one at a time for all processes of the
/// app: the caller holds the lock.
pub(crate) fn install(source: &Path, target: &Path, version: &str) -> Result<(), String> {
    recover(target)?;
    if find(target) == Found::Yours {
        return Err(yours(target));
    }
    let files = files(source).map_err(at(source))?;
    let fresh = beside(target, NEW)?;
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
        .map_err(at(target))
        .and_then(|()| swap(target, Some(&fresh)));
    if done.is_err() {
        let _ = fs::remove_dir_all(&fresh);
    }
    done
}

/// Takes away the app's copy at `target`, never another.
pub(crate) fn remove(target: &Path) -> Result<(), String> {
    recover(target)?;
    if find(target) == Found::Yours {
        return Err(yours(target));
    }
    swap(target, None)
}

/// Finishes what a run that was stopped left: the copy it had moved aside
/// goes back if nothing took its place, and what it was writing or deleting
/// goes away. A copy moved aside that the user changed is kept.
pub(crate) fn recover(target: &Path) -> Result<(), String> {
    for what in [NEW, GONE] {
        clear(&beside(target, what)?)?;
    }
    let old = beside(target, OLD)?;
    match (find(&old), find(target)) {
        (Found::Missing, _) => Ok(()),
        (_, Found::Missing) => fs::rename(&old, target).map_err(at(target)),
        (Found::Installed(_), _) => discard(&old, target),
        (Found::Yours, _) => Err(kept(&old)),
    }
}

/// Puts `fresh`, or nothing, where the app's copy at `target` is. The copy is
/// moved aside whole, so an agent never reads half of it, and is looked at
/// again there: an edit saved since the last look goes back with it.
fn swap(target: &Path, fresh: Option<&Path>) -> Result<(), String> {
    let old = beside(target, OLD)?;
    let had = match fs::rename(target, &old) {
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        moved => moved.map(|()| true).map_err(at(target))?,
    };
    if had && find(&old) == Found::Yours {
        fs::rename(&old, target).map_err(|_| kept(&old))?;
        return Err(yours(target));
    }
    if let Some(fresh) = fresh
        && let Err(error) = fs::rename(fresh, target)
    {
        if had {
            fs::rename(&old, target).map_err(|_| kept(&old))?;
        }
        return Err(at(target)(error));
    }
    if !had {
        return Ok(());
    }
    discard(&old, target)
}

/// Deletes the app's copy that was moved aside to `old`, unless a program
/// that still had a file of it open changed it there. It gets another name
/// first, so one deleted in part is not taken for an edited one.
fn discard(old: &Path, target: &Path) -> Result<(), String> {
    let gone = beside(target, GONE)?;
    fs::rename(old, &gone).map_err(at(old))?;
    if find(&gone) == Found::Yours {
        fs::rename(&gone, old).map_err(|_| kept(&gone))?;
        return Err(kept(old));
    }
    clear(&gone)
}

fn clear(folder: &Path) -> Result<(), String> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(at(folder)(error)),
        _ => Ok(()),
    }
}

fn at(path: &Path) -> impl Fn(io::Error) -> String {
    move |error| format!("{}: {error}", path.display())
}

fn yours(target: &Path) -> String {
    format!(
        "{} was changed or is not the app's, so it is left alone",
        target.display()
    )
}

fn kept(old: &Path) -> String {
    format!(
        "{} holds changes of yours: move it elsewhere first",
        old.display()
    )
}

/// What is being written, what was moved aside, and what is being deleted.
const NEW: &str = "new";
const OLD: &str = "old";
const GONE: &str = "gone";

/// The hidden name beside `target` for `what`.
fn beside(target: &Path, what: &str) -> Result<PathBuf, String> {
    let name = target
        .file_name()
        .ok_or_else(|| format!("{} has no name", target.display()))?;
    Ok(target.with_file_name(format!(".{}.{what}", name.to_string_lossy())))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "copy/tests.rs"]
mod tests;
