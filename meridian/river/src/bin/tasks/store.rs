//! Single-writer private state. All names are relative to the locked home fd.
use {
    super::{Rows, valid_rows},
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

pub(super) const NAME: &str = ".meridian-tasks.json";
const LIMIT: u64 = 8192;

fn flags() -> OFlags {
    OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn private(meta: &Metadata, mode: u32) -> bool {
    meta.uid() == geteuid().as_raw() && meta.mode() & 0o7777 == mode
}

fn directory(path: &Path) -> io::Result<File> {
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
struct Saved {
    id: (u64, u64),
    rows: Rows,
}

fn read(dir: &File, name: &str) -> io::Result<Option<Saved>> {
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
    // Only our exact encoding of [label, done] pairs is a valid checkpoint.
    let rows: Rows = serde_json::from_slice(&bytes)?;
    if !valid_rows(&rows) || serde_json::to_vec(&rows)? != bytes {
        return Err(invalid());
    }
    Ok(Some(Saved {
        id: identity(&meta),
        rows,
    }))
}

pub(super) struct Store {
    path: PathBuf,
    dir: File,
    saved: Option<Saved>,
}

impl Store {
    pub fn open(path: &Path) -> io::Result<Self> {
        let dir = directory(path)?;
        flock(&dir, FlockOperation::NonBlockingLockExclusive)?;
        let saved = read(&dir, NAME)?;
        Ok(Self {
            path: path.to_owned(),
            dir,
            saved,
        })
    }

    pub fn rows(&self) -> Rows {
        self.saved
            .as_ref()
            .map_or_else(Vec::new, |s| s.rows.clone())
    }

    fn unchanged(&self) -> io::Result<()> {
        if identity(&directory(&self.path)?.metadata()?) != identity(&self.dir.metadata()?)
            || read(&self.dir, NAME)? != self.saved
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub fn save(&mut self, rows: &[(String, bool)]) -> io::Result<()> {
        let bytes = serde_json::to_vec(rows)?;
        if !valid_rows(rows) || bytes.len() as u64 > LIMIT {
            return Err(invalid());
        }
        self.unchanged()?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| invalid())?
            .as_nanos();
        let name = format!(".meridian-tasks-{}-{stamp}.tmp", std::process::id());
        let temp = name.as_str();
        let dir = &self.dir;
        let mut file = File::from(openat(
            dir,
            temp,
            flags() | OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL,
            Mode::RUSR | Mode::WUSR,
        )?);
        let mut install = || -> io::Result<Saved> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            let staged = Saved {
                id: identity(&regular(&file)?),
                rows: rows.to_vec(),
            };
            if read(dir, temp)?.as_ref() != Some(&staged) {
                return Err(invalid());
            }
            self.unchanged()?;
            if self.saved.is_none() {
                renameat_with(dir, temp, dir, NAME, RenameFlags::NOREPLACE)?;
            } else {
                renameat(dir, temp, dir, NAME)?;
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
