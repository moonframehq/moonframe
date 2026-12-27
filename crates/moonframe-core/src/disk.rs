//! The files a workspace loads from, which can be read ahead on another
//! thread: [`record`] keeps every answer the disk gave, and under [`replay`]
//! the same questions get the same answers without asking it again. What
//! was not asked before still goes to the disk.

use std::{
    cell::RefCell,
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

/// What the disk answered, by path.
#[derive(Default)]
pub(crate) struct Answers {
    dirs: HashMap<PathBuf, bool>,
    files: HashMap<PathBuf, bool>,
    lists: HashMap<PathBuf, Answer<Vec<PathBuf>>>,
    sizes: HashMap<PathBuf, Option<u64>>,
    texts: HashMap<PathBuf, Answer<Vec<u8>>>,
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
        texts.map(|(path, text)| (path.as_path(), text.as_deref().ok()))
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

pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    if !on_this_thread() {
        return fs::read(path);
    }
    ask(
        path,
        |answers| &mut answers.texts,
        |path| fs::read(path).map_err(kept_error),
    )
    .map_err(told)
}

pub(crate) fn read_to_string(path: &Path) -> io::Result<String> {
    if !on_this_thread() {
        return fs::read_to_string(path);
    }
    String::from_utf8(read(path)?).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )
    })
}
