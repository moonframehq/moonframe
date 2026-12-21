//! Single-writer private storage shared by the M11 and M13 workers.
use {
    rustix::{
        fs::{
            self, AtFlags, FlockOperation, Mode, OFlags, RenameFlags, flock, openat, renameat,
            renameat_with, unlinkat,
        },
        io::Errno,
        process::geteuid,
    },
    std::{
        fs::{File, Metadata},
        io::{self, Read, Write},
        os::unix::fs::MetadataExt,
        path::{Component, Path, PathBuf},
        time::{SystemTime, UNIX_EPOCH},
    },
};

pub(super) trait Format: Clone + PartialEq {
    const NAME: &str;
    const SUBDIR: Option<&'static str> = None;

    fn decode(bytes: &[u8]) -> io::Result<Self>;
    fn encode(&self) -> io::Result<Vec<u8>>;
}

// Legacy Tasks stores only [label, done] pairs. Keep disk validation
// independent of each host's input and view checks.
impl Format for Vec<(String, bool)> {
    const NAME: &str = ".meridian-tasks.json";

    fn decode(bytes: &[u8]) -> io::Result<Self> {
        Ok(serde_json::from_slice(bytes)?)
    }

    fn encode(&self) -> io::Result<Vec<u8>> {
        if self.len() > 24
            || self.iter().any(|(label, _)| {
                label.len() > 120
                    || label.trim().is_empty()
                    || label
                        .chars()
                        .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}'))
            })
        {
            return Err(invalid());
        }
        Ok(serde_json::to_vec(self)?)
    }
}

const LIMIT: u64 = 8192;

fn flags() -> OFlags {
    OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK
}

pub(super) fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn private(meta: &Metadata, mode: u32) -> bool {
    meta.uid() == geteuid().as_raw() && meta.mode() & 0o7777 == mode
}

fn home_dir(path: &Path) -> io::Result<File> {
    let mut parts = path.components();
    if parts.next() != Some(Component::RootDir) {
        return Err(invalid());
    }
    let options = flags() | OFlags::RDONLY | OFlags::DIRECTORY;
    let mut dir = fs::open("/", options, Mode::empty())?;
    for part in parts {
        let Component::Normal(name) = part else {
            return Err(invalid());
        };
        dir = openat(&dir, name, options, Mode::empty())?;
    }
    let home = File::from(dir);
    if !private(&home.metadata()?, 0o700) {
        return Err(invalid());
    }
    Ok(home)
}

fn directory<T: Format>(path: &Path, create: bool) -> io::Result<File> {
    let home = home_dir(path)?;
    let Some(name) = T::SUBDIR else {
        return Ok(home);
    };
    if create {
        match fs::mkdirat(&home, name, Mode::RWXU) {
            Ok(()) | Err(Errno::EXIST) => {},
            Err(error) => return Err(error.into()),
        }
    }
    let options = flags() | OFlags::RDONLY | OFlags::DIRECTORY;
    let dir = File::from(openat(&home, name, options, Mode::empty())?);
    if !private(&dir.metadata()?, 0o700) {
        return Err(invalid());
    }
    // Also cover a directory created by a racing opener or a previous
    // attempt whose parent sync failed. Never recreate it during a save.
    if create {
        home.sync_all()?;
    }
    Ok(dir)
}

fn identity(meta: &Metadata) -> (u64, u64) {
    (meta.dev(), meta.ino())
}

fn regular(file: &File) -> io::Result<Metadata> {
    let meta = file.metadata()?;
    if !meta.is_file() || !private(&meta, 0o600) || meta.nlink() != 1 || meta.len() > LIMIT {
        return Err(invalid());
    }
    Ok(meta)
}

#[derive(PartialEq)]
struct Saved<T> {
    id: (u64, u64),
    state: T,
}

fn read<T: Format>(dir: &File, name: &str) -> io::Result<Option<Saved<T>>> {
    let file = match openat(dir, name, flags() | OFlags::RDONLY, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(Errno::NOENT) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let meta = regular(&file)?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(invalid());
    }
    let state = T::decode(&bytes)?;
    if state.encode()? != bytes {
        return Err(invalid());
    }
    Ok(Some(Saved {
        id: identity(&meta),
        state,
    }))
}

pub(super) struct Disk<T> {
    path: PathBuf,
    dir: File,
    saved: Option<Saved<T>>,
}

impl<T: Format> Disk<T> {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let dir = directory::<T>(path, true)?;
        flock(&dir, FlockOperation::NonBlockingLockExclusive)?;
        let saved = read(&dir, T::NAME)?;
        Ok(Self {
            path: path.to_owned(),
            dir,
            saved,
        })
    }

    pub(super) fn load(&self) -> Option<&T> {
        self.saved.as_ref().map(|s| &s.state)
    }

    fn unchanged(&self) -> io::Result<()> {
        let current = directory::<T>(&self.path, false)?;
        if identity(&current.metadata()?) != identity(&self.dir.metadata()?)
            || read(&self.dir, T::NAME)? != self.saved
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn save(&mut self, state: &T) -> io::Result<()> {
        let bytes = state.encode()?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid());
        }
        self.unchanged()?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| invalid())?
            .as_nanos();
        let name = format!("{}-{}-{stamp}.tmp", T::NAME, std::process::id());
        let temp = name.as_str();
        let dir = &self.dir;
        let mut file = File::from(openat(
            dir,
            temp,
            flags() | OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL,
            Mode::RUSR | Mode::WUSR,
        )?);
        let mut install = || -> io::Result<Saved<T>> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            let staged = Saved {
                id: identity(&regular(&file)?),
                state: state.clone(),
            };
            if read(dir, temp)?.as_ref() != Some(&staged) {
                return Err(invalid());
            }
            self.unchanged()?;
            if self.saved.is_none() {
                renameat_with(dir, temp, dir, T::NAME, RenameFlags::NOREPLACE)?;
            } else {
                renameat(dir, temp, dir, T::NAME)?;
            }
            Ok(staged)
        };
        let staged = install().inspect_err(|_| {
            let _ = unlinkat(dir, temp, AtFlags::empty());
        })?;
        dir.sync_all()?;
        self.saved = Some(staged);
        Ok(())
    }
}
