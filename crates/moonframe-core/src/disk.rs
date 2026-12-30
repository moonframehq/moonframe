//! The files a workspace loads from, which can be read ahead on another
//! thread: [`record`] keeps every answer the disk gave, and under [`replay`]
//! the same questions get the same answers without asking it again. What
//! was not asked before still goes to the disk.

use std::{
    cell::RefCell,
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

/// What the disk answered, by path.
#[derive(Default)]
pub(crate) struct Answers {
    dirs: HashMap<PathBuf, bool>,
    files: HashMap<PathBuf, bool>,
    lists: HashMap<PathBuf, Answer<Vec<PathBuf>>>,
    sizes: HashMap<PathBuf, Option<u64>>,
    texts: HashMap<PathBuf, Answer<Contents>>,
}

/// Keep a component's allocation through recording, preview compilation and
/// replay. Invalid UTF-8 must still be available byte for byte to the host
/// when it checks what a plugin supplied.
#[derive(Clone)]
enum Contents {
    Text(Arc<str>),
    Binary(Arc<[u8]>),
}

impl Contents {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Text(text) => text.as_bytes(),
            Self::Binary(bytes) => bytes,
        }
    }
}

/// An error is kept by its kind and words: `io::Error` cannot be cloned.
type Answer<T> = Result<T, (io::ErrorKind, String)>;

enum Mode {
    Disk,
    Recording(Answers),
    Replaying(Answers),
}

thread_local! {
    static MODE: RefCell<Mode> = const { RefCell::new(Mode::Disk) };
}

impl Answers {
    /// What each file read held; none where it could not be read.
    pub(crate) fn texts(&self) -> impl Iterator<Item = (&Path, Option<&[u8]>)> {
        let texts = self.texts.iter();
        texts.map(|(path, text)| (path.as_path(), text.as_ref().ok().map(Contents::bytes)))
    }
}

/// Back to the disk, however the work ends.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        MODE.replace(Mode::Disk);
    }
}

/// Runs `read`, keeping what it reads on this thread.
pub(crate) fn record(read: impl FnOnce()) -> Answers {
    MODE.replace(Mode::Recording(Answers::default()));
    let _restore = Restore;
    read();
    match MODE.replace(Mode::Disk) {
        Mode::Recording(answers) => answers,
        _ => Answers::default(),
    }
}

/// Runs `load`, answering what it reads on this thread from `answers`.
pub(crate) fn replay<T>(answers: Answers, load: impl FnOnce() -> T) -> T {
    MODE.replace(Mode::Replaying(answers));
    let _restore = Restore;
    load()
}

/// Whether reads must stay on this thread, to be kept or answered.
pub(crate) fn on_this_thread() -> bool {
    MODE.with_borrow(|mode| !matches!(mode, Mode::Disk))
}

/// The kept answer to one question, or the disk's, kept while recording.
fn ask<T: Clone>(
    path: &Path,
    kept: fn(&mut Answers) -> &mut HashMap<PathBuf, T>,
    disk: impl FnOnce(&Path) -> T,
) -> T {
    let known = MODE.with_borrow_mut(|mode| match mode {
        Mode::Replaying(answers) => kept(answers).get(path).cloned(),
        _ => None,
    });
    known.unwrap_or_else(|| {
        let answer = disk(path);
        MODE.with_borrow_mut(|mode| {
            if let Mode::Recording(answers) = mode {
                kept(answers).insert(path.to_owned(), answer.clone());
            }
        });
        answer
    })
}

fn kept_error(error: io::Error) -> (io::ErrorKind, String) {
    (error.kind(), error.to_string())
}

fn told((kind, text): (io::ErrorKind, String)) -> io::Error {
    io::Error::new(kind, text)
}

pub(crate) fn is_dir(path: &Path) -> bool {
    ask(path, |answers| &mut answers.dirs, Path::is_dir)
}

pub(crate) fn is_file(path: &Path) -> bool {
    ask(path, |answers| &mut answers.files, Path::is_file)
}

/// A file's size, if it can be told.
pub(crate) fn size(path: &Path) -> Option<u64> {
    ask(
        path,
        |answers| &mut answers.sizes,
        |path| fs::metadata(path).ok().map(|meta| meta.len()),
    )
}

/// The paths in the folder `path`.
pub(crate) fn list(path: &Path) -> io::Result<Vec<PathBuf>> {
    ask(
        path,
        |answers| &mut answers.lists,
        |path| {
            let entries = fs::read_dir(path).map_err(kept_error)?;
            Ok(entries.flatten().map(|entry| entry.path()).collect())
        },
    )
    .map_err(told)
}

fn contents(path: &Path) -> io::Result<Contents> {
    ask(
        path,
        |answers| &mut answers.texts,
        |path| {
            let bytes = fs::read(path).map_err(kept_error)?;
            Ok(match String::from_utf8(bytes) {
                Ok(text) => Contents::Text(text.into()),
                Err(error) => Contents::Binary(error.into_bytes().into()),
            })
        },
    )
    .map_err(told)
}

pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    if !on_this_thread() {
        return fs::read(path);
    }
    Ok(contents(path)?.bytes().to_vec())
}

pub(crate) fn read_to_string(path: &Path) -> io::Result<String> {
    if !on_this_thread() {
        return fs::read_to_string(path);
    }
    Ok(read_source(path)?.to_string())
}

pub(crate) fn read_source(path: &Path) -> io::Result<Arc<str>> {
    if !on_this_thread() {
        return fs::read_to_string(path).map(Arc::from);
    }
    match contents(path)? {
        Contents::Text(text) => Ok(text),
        Contents::Binary(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_shares_source_and_preserves_unreadable_inputs() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("part.luau");
        let binary = dir.path().join("invalid.luau");
        let missing = dir.path().join("missing.luau");
        fs::write(&source, "return 1")?;
        fs::write(&binary, [0xff])?;
        let mut first = None;
        let answers = record(|| {
            first = read_source(&source).ok();
            assert!(read_source(&binary).is_err());
            assert!(read_source(&missing).is_err());
        });
        let first = first.ok_or_else(|| io::Error::other("source not recorded"))?;
        let files: HashMap<_, _> = answers.texts().collect();
        assert_eq!(files[source.as_path()], Some(first.as_bytes()));
        assert_eq!(files[binary.as_path()], Some([0xff].as_slice()));
        assert_eq!(files[missing.as_path()], None);

        fs::write(&source, "return 2")?;
        fs::write(&binary, "valid now")?;
        fs::write(&missing, "exists now")?;
        replay(answers, || -> io::Result<()> {
            assert!(Arc::ptr_eq(&first, &read_source(&source)?));
            assert_eq!(read(&binary)?, [0xff]);
            assert!(read_to_string(&binary).is_err_and(|e| e.kind() == io::ErrorKind::InvalidData));
            assert!(read_source(&missing).is_err_and(|e| e.kind() == io::ErrorKind::NotFound));
            Ok(())
        })?;
        assert_eq!(&*read_source(&source)?, "return 2");
        Ok(())
    }
}
