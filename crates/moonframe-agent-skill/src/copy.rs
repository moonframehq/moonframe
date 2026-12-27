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
    let Some(Mark { version, wrote }) = mark(target) else {
        return Found::Yours;
    };
    match files(target) {
        Ok(files) if digest(&files) == wrote => Found::Installed(version),
        _ => Found::Yours,
    }
}

/// What the app last wrote in a copy, whatever became of it since.
pub(crate) struct Mark {
    pub(crate) version: String,
    /// The digest of its files then, as [`shipped`] gives it.
    pub(crate) wrote: String,
}

/// The mark of the copy at `target`; none in what the app never put there,
/// or through a link, which is the user's.
pub(crate) fn mark(target: &Path) -> Option<Mark> {
    if !fs::symlink_metadata(target).ok()?.is_dir() {
        return None;
    }
    let mark = fs::read_to_string(target.join(MARK)).ok()?;
    let (version, wrote) = mark.trim().split_once(' ')?;
    Some(Mark {
        version: version.to_owned(),
        wrote: wrote.to_owned(),
    })
}

/// The digest of the skill the app has in `source`.
pub(crate) fn shipped(source: &Path) -> Result<String, String> {
    files(source)
        .map(|files| digest(&files))
        .map_err(at(source))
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
    prepare(target)?;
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
    finish(target).and(done)
}

/// Puts the skill where a copy the user edited is, which moves whole to
/// `aside`: nothing of it is deleted. Says whether there was one to move.
pub(crate) fn replace(
    source: &Path,
    target: &Path,
    version: &str,
    aside: &Path,
) -> Result<bool, String> {
    recover(target)?;
    let edited = find(target) == Found::Yours;
    if edited {
        if mark(target).is_none() {
            return Err(yours(target));
        }
        let parent = aside.parent().map_or(Ok(()), fs::create_dir_all);
        parent
            .and_then(|()| fs::rename(target, aside))
            .map_err(at(aside))?;
    }
    if let Err(problem) = install(source, target, version) {
        if edited {
            fs::rename(aside, target).map_err(|_| kept(aside))?;
        }
        return Err(problem);
    }
    Ok(edited)
}

/// Takes away the app's copy at `target`, never another.
pub(crate) fn remove(target: &Path) -> Result<(), String> {
    recover(target)?;
    match find(target) {
        Found::Missing => return Ok(()),
        Found::Yours => return Err(yours(target)),
        Found::Installed(_) => {},
    }
    prepare(target)?;
    let done = swap(target, None);
    finish(target).and(done)
}

/// Finishes what a run that was stopped left: the copy it had moved aside
/// goes back if nothing took its place, and what it was writing or deleting
/// goes away. A copy moved aside that the user changed is kept.
pub(crate) fn recover(target: &Path) -> Result<(), String> {
    if !working(target)? {
        return Ok(());
    }
    let old = beside(target, OLD)?;
    match (find(&old), find(target)) {
        (Found::Missing, _) => {},
        (_, Found::Missing) => fs::rename(&old, target).map_err(at(target))?,
        (Found::Installed(_), _) => {
            clear(&beside(target, GONE)?)?;
            discard(&old, target)?;
        },
        (Found::Yours, _) => return Err(kept(&old)),
    }
    finish(target)
}

/// Whether the app's working folder for `target` is there. Another's folder
/// of that name, without the app's note in it, is an error and stays.
fn working(target: &Path) -> Result<bool, String> {
    let work = work(target)?;
    match fs::symlink_metadata(&work) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(at(&work)(error)),
        Ok(meta) if meta.is_dir() && work.join(NOTE).is_file() => return Ok(true),
        Ok(_) => {},
    }
    // One made just before the app was stopped has nothing in it: this
    // deletes no folder that has.
    fs::remove_dir(&work).map(|()| false).map_err(|_| {
        format!(
            "{} is not the app's, and in its way: move it elsewhere first",
            work.display()
        )
    })
}

/// Makes the working folder, with the note that says whose it is.
fn prepare(target: &Path) -> Result<(), String> {
    if working(target)? {
        return Ok(());
    }
    let work = work(target)?;
    let parent = work.parent().map_or(Ok(()), fs::create_dir_all);
    parent
        .and_then(|()| fs::create_dir(&work))
        .and_then(|()| fs::write(work.join(NOTE), NOTE_TEXT))
        .map_err(at(&work))
}

/// Takes the working folder away, unless it holds a copy that was kept, or
/// anything the app did not put there.
fn finish(target: &Path) -> Result<(), String> {
    if !working(target)? {
        return Ok(());
    }
    for what in [NEW, GONE] {
        clear(&beside(target, what)?)?;
    }
    let work = work(target)?;
    let left = fs::read_dir(&work).map_err(at(&work))?.count();
    if left > 1 {
        return Ok(());
    }
    fs::remove_file(work.join(NOTE))
        .and_then(|()| fs::remove_dir(&work))
        .map_err(at(&work))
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
/// that still had a file of it open changed it there. It is
/// moved first, so one deleted in part is not taken for an edited one.
fn discard(old: &Path, target: &Path) -> Result<(), String> {
    if find(old) == Found::Yours {
        return Err(kept(old));
    }
    let gone = beside(target, GONE)?;
    fs::rename(old, &gone).map_err(at(old))?;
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

/// In the working folder: what is being written, what was moved aside, and
/// what is being deleted.
const NEW: &str = "new";
const OLD: &str = "old";
const GONE: &str = "gone";
/// The app writes this in its working folder before anything else.
const NOTE: &str = "made-by-the-app.txt";
const NOTE_TEXT: &str =
    "The app keeps a skill here while it replaces it, then deletes this folder.\n";

/// The working folder: hidden beside `target`, as only a move on one disk is
/// whole.
fn work(target: &Path) -> Result<PathBuf, String> {
    let name = target
        .file_name()
        .ok_or_else(|| format!("{} has no name", target.display()))?;
    Ok(target.with_file_name(format!(".{}.app-work", name.to_string_lossy())))
}

fn beside(target: &Path, what: &str) -> Result<PathBuf, String> {
    Ok(work(target)?.join(what))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "copy/tests.rs"]
mod tests;
