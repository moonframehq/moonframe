//! Documents and drafts in ordinary files.
//!
//! The trusted host binds an opaque ID to a path. Neither IDs, revisions nor
//! errors reveal one.
use {
    super::{DocumentStore, Draft, DraftStore, MAX_DOCUMENT_BYTES, Stored},
    crate::{Error, ObjectId, Revision, files, lock},
    serde::{Deserialize, Serialize},
    std::{
        collections::BTreeMap,
        fs::{self, File},
        io::Write,
        path::{Path, PathBuf},
        sync::Mutex,
    },
};

/// Documents at paths the host chose.
///
/// A save compares the file's bytes with those the draft began from, never
/// only its size and time. Saves take turns: within this store everywhere,
/// and with other processes using it on Unix, through a lock on the folder.
/// Other programs take no such lock, so a save also swaps the new file in and
/// checks what came out. An unexpected file goes back, unless an even newer
/// one took the place. That one stays, and the displaced file is kept beside
/// it as `.moonframe-<id>.kept`. No save made elsewhere is ever deleted. On a
/// filesystem that can neither swap nor hard link files, saving over an
/// existing document returns [`Error::Unsupported`].
#[derive(Default)]
pub struct FileDocuments {
    paths: Mutex<BTreeMap<ObjectId, PathBuf>>,
    saving: Mutex<()>,
}

impl FileDocuments {
    pub fn new() -> Self {
        Self::default()
    }

    /// Let `id` name `path`. Call from trusted host code only, never with a
    /// path that arrived in a message or a checkpoint.
    pub fn bind(&self, id: ObjectId, path: impl Into<PathBuf>) {
        lock(&self.paths).insert(id, path.into());
    }

    /// Withdraw access. Later reads and saves are `Denied`.
    pub fn unbind(&self, id: &ObjectId) {
        lock(&self.paths).remove(id);
    }

    fn path(&self, id: &ObjectId) -> Result<PathBuf, Error> {
        lock(&self.paths).get(id).cloned().ok_or(Error::Denied)
    }
}

impl DocumentStore for FileDocuments {
    fn read(&self, id: &ObjectId) -> Result<Option<Stored>, Error> {
        read(&self.path(id)?)
    }

    fn replace(
        &self,
        id: &ObjectId,
        expected: Option<&Stored>,
        content: &[u8],
    ) -> Result<Revision, Error> {
        let path = self.path(id)?;
        let _turn = lock(&self.saving);
        let _folder = turn(&path)?;
        let temp = files::beside(&path, "tmp")?;
        let mut file = files::create(&temp)?;
        let mut ours = None;
        let written = (|| {
            file.write_all(content).map_err(files::code)?;
            if let Some(expected) = expected {
                if !holds(&path, &expected.content) {
                    return Err(Error::Conflict);
                }
                let meta = path.symlink_metadata().map_err(files::code)?;
                file.set_permissions(meta.permissions())
                    .map_err(files::code)?;
            }
            file.sync_all().map_err(files::code)?;
            // Read from our own handle before publishing it. Any later write
            // to the file then has another revision.
            let stamp = file_revision(&file)?;
            ours = Some(stamp.clone());
            match expected {
                Some(expected) => {
                    let is_ours =
                        |at: &Path| stamp_of(at).as_ref() == Some(&stamp) && holds(at, content);
                    swap(&temp, &path, &expected.content, &is_ours)?;
                },
                None => place(&temp, &path)?,
            }
            Ok(stamp)
        })();
        // After a success this is the replaced file, whose content the draft
        // began from, or nothing. After a refusal, remove only our own.
        if written.is_ok() || ours.is_none() || ours == stamp_of(&temp) {
            let _ = fs::remove_file(&temp);
        }
        files::sync_folder(&path);
        written
    }
}

/// Wait for other processes saving in this folder. Swapping back after a
/// conflict could otherwise displace a save made between the two swaps.
/// A filesystem without locks still has the check in [`swap`].
fn turn(_path: &Path) -> Result<Option<File>, Error> {
    #[cfg(unix)]
    {
        let folder = File::open(_path.parent().ok_or(Error::Invalid)?).map_err(files::code)?;
        Ok(folder.lock().is_ok().then_some(folder))
    }
    #[cfg(not(unix))]
    Ok(None)
}

fn read(path: &Path) -> Result<Option<Stored>, Error> {
    let Some(mut file) = files::open(path)? else {
        return Ok(None);
    };
    let before = file_revision(&file)?;
    let content = files::read(&mut file, MAX_DOCUMENT_BYTES)?;
    if before != file_revision(&file)? {
        return Err(Error::Busy);
    }
    Ok(Some(Stored {
        revision: before,
        content: content.into(),
    }))
}

/// Whether the file at `path` is there with exactly `content`.
fn holds(path: &Path, content: &[u8]) -> bool {
    let same = |mut file: File| {
        let long = file
            .metadata()
            .is_ok_and(|meta| meta.len() != content.len() as u64);
        !long && files::read(&mut file, MAX_DOCUMENT_BYTES).is_ok_and(|now| now == content)
    };
    files::open(path).ok().flatten().is_some_and(same)
}

// A replacement can share every timestamp and the length of its predecessor
// on Windows. Use the open handle for both save and read, even before rename.
#[cfg(windows)]
fn file_revision(file: &File) -> Result<Revision, Error> {
    let info = winapi_util::file::information(file).map_err(files::code)?;
    let volume = info.volume_serial_number();
    let index = info.file_index();
    let size = info.file_size();
    let modified = info.last_write_time().ok_or(Error::Unsupported)?;
    Revision::new(format!("{volume:x}-{index:x}-{size:x}-{modified:x}"))
}

#[cfg(windows)]
fn stamp_of(path: &Path) -> Option<Revision> {
    file_revision(&files::open(path).ok()??).ok()
}

#[cfg(not(windows))]
fn file_revision(file: &File) -> Result<Revision, Error> {
    revision(&file.metadata().map_err(files::code)?)
}

#[cfg(not(windows))]
fn stamp_of(path: &Path) -> Option<Revision> {
    path.symlink_metadata()
        .ok()
        .and_then(|meta| revision(&meta).ok())
}

/// Identity, size and modification time: a name for what was read, not proof
/// that nothing changed, which takes the bytes. Not a content digest: a
/// checkpoint carries revisions, and a digest would confirm a guess at
/// private text.
#[cfg(not(windows))]
fn revision(meta: &fs::Metadata) -> Result<Revision, Error> {
    let modified = meta
        .modified()
        .map_err(|_| Error::Unsupported)?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    #[cfg(unix)]
    let (device, file) = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(unix))]
    let (device, file) = (
        0,
        meta.created()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |time| time.as_nanos()),
    );
    Revision::new(format!("{device:x}-{file:x}-{:x}-{modified:x}", meta.len()))
}

/// Put `temp` at `path` if what was there still holds `expected`. On success
/// `temp` is the replaced file or nothing.
fn swap(
    temp: &Path,
    path: &Path,
    expected: &[u8],
    _ours: &dyn Fn(&Path) -> bool,
) -> Result<(), Error> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use rustix::{
            fs::{CWD, RenameFlags, renameat_with},
            io::Errno,
        };
        match renameat_with(CWD, temp, CWD, path, RenameFlags::EXCHANGE) {
            Ok(()) if holds(temp, expected) => return Ok(()),
            Ok(()) => {
                roll_back(temp, path, _ours)?;
                return Err(Error::Conflict);
            },
            Err(Errno::NOENT) => return Err(Error::Conflict),
            Err(Errno::INVAL | Errno::NOTSUP | Errno::NOSYS) => {},
            Err(error) => return Err(files::code(error.into())),
        }
    }
    swap_aside(temp, path, expected)
}

/// Undo a swap that brought out an unexpected file, now at `temp`. A second
/// swap could take a save made meanwhile out of its place, so this moves what
/// is at `path` aside, looks at it, and fills the place only while it is empty.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn roll_back(temp: &Path, path: &Path, ours: &dyn Fn(&Path) -> bool) -> Result<(), Error> {
    let aside = files::beside(path, "tmp")?;
    let moved = fs::rename(path, &aside);
    if moved.is_ok() && !ours(&aside) {
        // Someone saved over ours. Theirs is newer than what came out.
        put_back(&aside, path)?;
        return keep(temp);
    }
    put_back(temp, path)?;
    if moved.is_ok() {
        let _ = fs::remove_file(&aside);
    }
    Ok(())
}

/// [`swap`] where files cannot be exchanged. The path is briefly empty, and
/// whoever fills it first wins.
fn swap_aside(temp: &Path, path: &Path, expected: &[u8]) -> Result<(), Error> {
    let aside = files::beside(path, "tmp")?;
    // Prove that links work before taking the document out of its place.
    fs::hard_link(temp, &aside).map_err(|_| Error::Unsupported)?;
    fs::remove_file(&aside).map_err(files::code)?;
    fs::rename(path, &aside).map_err(|error| match files::code(error) {
        Error::Stale => Error::Conflict,
        error => error,
    })?;
    if !holds(&aside, expected) {
        put_back(&aside, path)?;
        return Err(Error::Conflict);
    }
    let placed = place(temp, path);
    match placed {
        // Filled meanwhile: the newer save stays. What was aside is only
        // what the draft began from.
        Ok(()) | Err(Error::Conflict) => {
            let _ = fs::remove_file(&aside);
        },
        Err(_) => put_back(&aside, path)?,
    }
    placed
}

/// Move `from` to `to` only if nothing is there, else `Conflict`.
fn place(from: &Path, to: &Path) -> Result<(), Error> {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use rustix::{
            fs::{CWD, RenameFlags, renameat_with},
            io::Errno,
        };
        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            Err(Errno::INVAL | Errno::NOTSUP | Errno::NOSYS) => {},
            done => return done.map_err(|error| files::code(error.into())),
        }
    }
    // A link never replaces a file either.
    fs::hard_link(from, to).map_err(|error| match files::code(error) {
        Error::Unavailable => Error::Unsupported,
        error => error,
    })?;
    let _ = fs::remove_file(from);
    Ok(())
}

/// Return someone's file to its place, or keep it when a newer one is there.
fn put_back(from: &Path, path: &Path) -> Result<(), Error> {
    place(from, path).or_else(|_| keep(from))
}

/// Out of the way of cleanup, for a person to find.
fn keep(file: &Path) -> Result<(), Error> {
    fs::rename(file, file.with_extension("kept")).map_err(files::code)
}

const DRAFT_FORMAT: &str = "moonframe.draft";
const DRAFT_VERSION: u16 = 1;
const MAX_DRAFT_HEADER: usize = 1024;

#[derive(Serialize, Deserialize)]
struct Header {
    format: String,
    version: u16,
    base: Option<Base>,
}

/// The stored content the draft began from. Its bytes come before the
/// draft's, so a change that kept the file's size and time is noticed.
#[derive(Serialize, Deserialize)]
struct Base {
    revision: Revision,
    bytes: usize,
}

/// Drafts in a folder only this user can read. One process at a time owns
/// the folder, so two windows cannot write over each other's recovery.
pub struct FileDrafts {
    folder: PathBuf,
    _lock: File,
}

impl FileDrafts {
    /// Returns `Busy` while another process holds the folder, and `Denied`
    /// when it is not private: see [`crate::private_folder`].
    pub fn open(folder: impl AsRef<Path>) -> Result<Self, Error> {
        let folder = files::private_folder(folder.as_ref())?;
        let lock = files::lock_file(&folder.join("lock"), false)?;
        Ok(Self {
            folder,
            _lock: lock,
        })
    }

    /// The documents with a waiting draft, to offer recovery at launch.
    pub fn waiting(&self) -> Result<Vec<ObjectId>, Error> {
        let mut waiting = Vec::new();
        for entry in fs::read_dir(&self.folder).map_err(files::code)? {
            let name = entry.map_err(files::code)?.file_name();
            if let Some(id) = name
                .to_str()
                .and_then(|name| name.strip_suffix(".draft"))
                .and_then(decode)
            {
                waiting.push(id);
            }
        }
        waiting.sort();
        Ok(waiting)
    }

    fn path(&self, id: &ObjectId) -> PathBuf {
        self.folder.join(format!("{}.draft", encode(id)))
    }
}

/// A file name for any ID, at most 161 bytes long. Some filesystems ignore
/// case and some names hold no `:` or have a meaning before a `.`, so the
/// name is lowercase and ends in a mask of the letters that were not.
fn encode(id: &ObjectId) -> String {
    let mut upper = 0_u128;
    let mut name = String::new();
    for (at, byte) in id.as_str().bytes().enumerate() {
        if byte.is_ascii_uppercase() {
            upper |= 1 << at;
        }
        name.push(match byte {
            b'.' => '+',
            b':' => '=',
            _ => char::from(byte.to_ascii_lowercase()),
        });
    }
    format!("{name}~{upper:x}")
}

fn decode(name: &str) -> Option<ObjectId> {
    let (letters, upper) = name.split_once('~')?;
    let upper = u128::from_str_radix(upper, 16).ok()?;
    let id: String = letters
        .chars()
        .enumerate()
        .map(|(at, letter)| match letter {
            '+' => '.',
            '=' => ':',
            _ if at < 128 && upper >> at & 1 == 1 => letter.to_ascii_uppercase(),
            _ => letter,
        })
        .collect();
    // Only the name this ID gets, not another spelling of it.
    ObjectId::new(id).ok().filter(|id| encode(id) == name)
}

impl DraftStore for FileDrafts {
    fn load(&self, id: &ObjectId) -> Result<Option<Draft>, Error> {
        let Some(mut file) = files::open(&self.path(id))? else {
            return Ok(None);
        };
        let mut bytes = files::read(&mut file, 2 * MAX_DOCUMENT_BYTES + MAX_DRAFT_HEADER)?;
        let end = bytes
            .iter()
            .take(MAX_DRAFT_HEADER)
            .position(|&byte| byte == b'\n')
            .ok_or(Error::Invalid)?;
        let header: Header = serde_json::from_slice(&bytes[..end]).map_err(|_| Error::Invalid)?;
        if header.format != DRAFT_FORMAT {
            return Err(Error::Invalid);
        }
        if header.version != DRAFT_VERSION {
            return Err(Error::Unsupported);
        }
        bytes.drain(..=end);
        let base = match header.base {
            Some(base) if base.bytes <= bytes.len() => {
                let content = bytes.split_off(base.bytes);
                Some(Stored {
                    revision: base.revision,
                    content: std::mem::replace(&mut bytes, content).into(),
                })
            },
            Some(_) => return Err(Error::Invalid),
            None => None,
        };
        Ok(Some(Draft {
            base,
            content: bytes,
        }))
    }

    fn keep(&self, id: &ObjectId, draft: &Draft) -> Result<(), Error> {
        let header = serde_json::to_vec(&Header {
            format: DRAFT_FORMAT.into(),
            version: DRAFT_VERSION,
            base: draft.base.as_ref().map(|base| Base {
                revision: base.revision.clone(),
                bytes: base.content.len(),
            }),
        })
        .map_err(|_| Error::Invalid)?;
        let base = draft.base.as_ref().map_or(&[][..], |base| &base.content);
        files::write(&self.path(id), &[&header, b"\n", base, &draft.content])
    }

    fn remove(&self, id: &ObjectId) -> Result<(), Error> {
        match fs::remove_file(self.path(id)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(files::code(error)),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[cfg(any(unix, windows))]
    #[test]
    fn equal_size_and_timestamps_do_not_alias_distinct_files() {
        let dir = tempfile::tempdir().unwrap();
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let times = fs::FileTimes::new().set_modified(time);
        #[cfg(windows)]
        let times = {
            use std::os::windows::fs::FileTimesExt;
            times.set_created(time)
        };
        let stamp = |name: &str| {
            let path = dir.path().join(name);
            fs::write(&path, b"abc").unwrap();
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_times(times)
                .unwrap();
            let stored = read(&path).unwrap().unwrap();
            assert_eq!(stamp_of(&path).as_ref(), Some(&stored.revision));
            stored.revision
        };
        assert_ne!(stamp("one"), stamp("two"));
    }

    #[test]
    fn draft_names_keep_ids_apart_and_private() {
        let mut seen = std::collections::BTreeSet::new();
        let long = ["A".repeat(128), ":".repeat(128), "aZ".repeat(64)];
        let short = [
            "a", "A", "aB", "Ab", "note:1", "note.1", "a.b_c", "x-1", "con",
        ];
        for id in short.map(str::to_owned).into_iter().chain(long) {
            let id = ObjectId::new(id).unwrap();
            let name = encode(&id);
            assert!(name.len() <= 161, "{name}");
            assert_eq!(name, name.to_lowercase());
            assert_eq!(decode(&name), Some(id));
            assert!(seen.insert(name));
        }
        for name in ["a", "a~", "a~2", "a~00", "A~0", "a~1~0", "~0", "a/b~0"] {
            assert_eq!(decode(name), None, "{name}");
        }
    }

    #[test]
    fn the_longest_id_keeps_a_draft() {
        let dir = tempfile::tempdir().unwrap();
        // Drafts are refused where a loose umask lets the group write.
        #[cfg(unix)]
        fs::set_permissions(
            dir.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let drafts = FileDrafts::open(dir.path().join("drafts")).unwrap();
        let id = ObjectId::new("Z".repeat(128)).unwrap();
        assert_eq!(drafts.load(&id), Ok(None));
        let draft = Draft {
            base: None,
            content: b"text".to_vec(),
        };
        drafts.keep(&id, &draft).unwrap();
        assert_eq!(drafts.load(&id), Ok(Some(draft)));
        assert_eq!(drafts.waiting().unwrap(), [id]);
    }

    /// Filesystems without an exchange take this path.
    #[test]
    fn moving_aside_refuses_and_restores_an_unexpected_file() {
        let dir = tempfile::tempdir().unwrap();
        let (path, temp) = (dir.path().join("note"), dir.path().join("new.tmp"));
        fs::write(&path, "one").unwrap();
        fs::write(&temp, "mine").unwrap();
        swap_aside(&temp, &path, b"one").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"mine");
        fs::write(&temp, "late").unwrap();
        assert_eq!(swap_aside(&temp, &path, b"one"), Err(Error::Conflict));
        assert_eq!(fs::read(&path).unwrap(), b"mine");
        assert_eq!(names(dir.path()), ["new.tmp", "note"], "nothing left aside");
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn kept(dir: &Path) -> Vec<String> {
        names(dir)
            .iter()
            .filter(|name| name.ends_with(".kept"))
            .map(|name| fs::read_to_string(dir.join(name)).unwrap())
            .collect()
    }

    /// `path` as a refused swap leaves it, `theirs` having come out.
    fn refused(at_path: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let (path, temp) = (dir.path().join("note"), dir.path().join("out.tmp"));
        fs::write(&path, at_path).unwrap();
        fs::write(&temp, "theirs").unwrap();
        (dir, path, temp)
    }

    #[test]
    fn a_rollback_returns_the_file_that_came_out() {
        let (dir, path, temp) = refused("ours");
        roll_back(&temp, &path, &|at| holds(at, b"ours")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        assert_eq!(names(dir.path()), ["note"]);
    }

    #[test]
    fn a_rollback_never_displaces_a_save_made_between_the_swaps() {
        // Before the rollback begins.
        let (dir, path, temp) = refused("newer");
        roll_back(&temp, &path, &|at| holds(at, b"ours")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"newer");
        assert_eq!(kept(dir.path()), ["theirs"]);

        // While ours is aside and the place is empty.
        let (dir, path, temp) = refused("ours");
        roll_back(&temp, &path, &|at| {
            fs::write(&path, "newest").unwrap();
            holds(at, b"ours")
        })
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"newest");
        assert_eq!(kept(dir.path()), ["theirs"]);

        // Both.
        let (dir, path, temp) = refused("newer");
        roll_back(&temp, &path, &|at| {
            fs::write(&path, "newest").unwrap();
            holds(at, b"ours")
        })
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"newest");
        let mut kept = kept(dir.path());
        kept.sort();
        assert_eq!(kept, ["newer", "theirs"]);
    }
}
