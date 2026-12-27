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
    put(source, target, version, false)
}

/// The same over a copy the user edited, which moves whole to [`edited`]:
/// nothing of it is deleted.
pub(crate) fn replace(source: &Path, target: &Path, version: &str) -> Result<(), String> {
    put(source, target, version, true)
}

fn put(source: &Path, target: &Path, version: &str, over_edits: bool) -> Result<(), String> {
    recover(target)?;
    if stays(target, over_edits) {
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
        .and_then(|()| swap(target, Some(&fresh), over_edits));
    finish(target).and(done)
}

/// Whether what is at `target` is not the app's to move: a copy the user
/// edited, unless they said so (`over_edits`), or what never was the app's.
fn stays(target: &Path, over_edits: bool) -> bool {
    find(target) == Found::Yours && !(over_edits && mark(target).is_some())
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
    let done = swap(target, None, false);
    finish(target).and(done)
}

/// Finishes what a run that was stopped left: the copy it had moved aside
/// goes back if nothing took its place, and what it was writing or deleting
/// goes away. A copy moved aside that the user changed goes to [`edited`].
pub(crate) fn recover(target: &Path) -> Result<(), String> {
    if !working(target)? {
        return Ok(());
    }
    let old = beside(target, OLD)?;
    match (find(&old), find(target)) {
        (Found::Missing, _) => {},
        (_, Found::Missing) => fs::rename(&old, target).map_err(at(target))?,
        _ => {
            clear(&beside(target, GONE)?)?;
            discard(&old, target)?;
        },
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
fn swap(target: &Path, fresh: Option<&Path>, over_edits: bool) -> Result<(), String> {
    let old = beside(target, OLD)?;
    let had = match fs::rename(target, &old) {
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        moved => moved.map(|()| true).map_err(at(target))?,
    };
    if had && stays(&old, over_edits) {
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

/// Deletes the app's copy that was moved aside to `old`. One the user edited,
/// maybe there through a file still open, goes to [`edited`] instead. It is
/// moved first, so one deleted in part is not taken for an edited one.
fn discard(old: &Path, target: &Path) -> Result<(), String> {
    if find(old) == Found::Yours {
        let folder = edited(target)?;
        fs::create_dir_all(&folder).map_err(at(&folder))?;
        let free = (1..1000)
            .map(|number| folder.join(number.to_string()))
            .find(|path| fs::symlink_metadata(path).is_err())
            .ok_or_else(|| kept(old))?;
        return fs::rename(old, &free).map_err(at(&free));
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
    hidden(target, "app-work")
}

/// Where copies the user edited go, by number, once the app's took their
/// place: a folder deeper than agents look for skills, on the same disk.
pub(crate) fn edited(target: &Path) -> Result<PathBuf, String> {
    hidden(target, "edited")
}

fn hidden(target: &Path, what: &str) -> Result<PathBuf, String> {
    let name = target
        .file_name()
        .ok_or_else(|| format!("{} has no name", target.display()))?;
    Ok(target.with_file_name(format!(".{}.{what}", name.to_string_lossy())))
}

fn beside(target: &Path, what: &str) -> Result<PathBuf, String> {
    Ok(work(target)?.join(what))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "copy/tests.rs"]
mod tests;
