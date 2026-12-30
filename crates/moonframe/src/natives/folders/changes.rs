//! These requests never reach Cabinet's writer. The user supplies just a new
//! leaf name. Resolve the source by row in the live listing, then review the
//! actual names and folder in the guarded mod. A confirmation only names that
//! pending review. No saved requests, arbitrary paths, overwrite or deletion.

use {
    super::{Data, Handle, Listing, Session},
    rustix::fs::{self, AtFlags, FileType, Mode, OFlags, RenameFlags},
    std::{
        fs::File,
        os::unix::fs::MetadataExt as _,
        path::{Component, Path, PathBuf},
        sync::{
            PoisonError,
            atomic::{AtomicI64, Ordering},
        },
    },
};

const CHANGED: &str = "The folder or item changed. Select it again.";
const DENIED: &str = "Only ordinary items inside the original folder can be changed. Links and hidden items are read-only.";
const INVALID: &str =
    "Use one visible name without separators, control characters or surrounding spaces.";
const EXISTS: &str = "That name is taken. Choose another name.";
const FLAGS: OFlags = OFlags::DIRECTORY
    .union(OFlags::RDONLY)
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW);

type Result<T> = std::result::Result<T, &'static str>;

pub(super) struct Changes {
    root: PathBuf,
    pinned: File,
    pending: Option<Review>,
    undo: Option<Rename>,
}

struct Review {
    ticket: i64,
    path: PathBuf,
    folder: File,
    revision: i64,
    source: Option<Rename>,
    name: String,
    undo: bool,
}

struct Rename {
    from: String,
    to: String,
    // Keep the inode alive through confirmation and undo, even after unlink.
    item: File,
    directory: (u64, u64),
}

fn identity(file: &File) -> Result<(u64, u64)> {
    let m = file.metadata().map_err(|_| CHANGED)?;
    Ok((m.dev(), m.ino()))
}

fn leaf(name: &str) -> Result<&str> {
    if name.is_empty()
        || name.len() > 255
        || name.trim() != name
        || name.starts_with('.')
        || name.contains(['/', '\\', ':', '\u{fffd}'])
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        || name.to_ascii_lowercase().ends_with(".app")
    {
        return Err(INVALID);
    }
    Ok(name)
}

fn directory(path: &Path) -> Result<File> {
    if !path.is_absolute() || path.parent().is_none() {
        return Err(DENIED);
    }
    let root = fs::open("/", FLAGS, Mode::empty()).map_err(|_| DENIED)?;
    descend(root.into(), path.strip_prefix("/").map_err(|_| DENIED)?)
}

fn descend(mut dir: File, relative: &Path) -> Result<File> {
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(DENIED);
        };
        let name = leaf(name.to_str().ok_or(DENIED)?)?;
        dir = fs::openat(&dir, name, FLAGS, Mode::empty())
            .map_err(|_| DENIED)?
            .into();
    }
    Ok(dir)
}

fn source(dir: &File, name: &str) -> Result<File> {
    let stat = fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|_| CHANGED)?;
    let kind = FileType::from_raw_mode(stat.st_mode);
    if !kind.is_dir() && !kind.is_file() {
        return Err(DENIED);
    }
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let item = File::from(fs::openat(dir, name, flags, Mode::empty()).map_err(|_| DENIED)?);
    let meta = item.metadata().map_err(|_| CHANGED)?;
    if !meta.is_dir() && (!meta.is_file() || meta.nlink() != 1 || meta.mode() & 0o111 != 0) {
        return Err(DENIED);
    }
    Ok(item)
}

impl Changes {
    pub(super) fn new(root: &Path) -> Option<Self> {
        Some(Self {
            root: root.to_owned(),
            pinned: directory(root).ok()?,
            pending: None,
            undo: None,
        })
    }

    fn current(&self, path: &Path) -> Result<File> {
        let root = &self.pinned;
        let relative = path.strip_prefix(&self.root).map_err(|_| DENIED)?;
        // Continue down the pinned tree, even if the original path was
        // swapped between checking it and walking the remaining components.
        if identity(&directory(&self.root)?)? != identity(root)? {
            return Err(CHANGED);
        }
        descend(root.try_clone().map_err(|_| CHANGED)?, relative)
    }

    fn prepare(&mut self, listing: &Listing, msg: &Data) -> Result<Data> {
        static NEXT: AtomicI64 = AtomicI64::new(1);
        let path = PathBuf::from(&listing.path);
        let dir = listing.directories.get(&listing.path).ok_or(CHANGED)?;
        let revision = dir.get("revision").and_then(Data::as_i64).ok_or(CHANGED)?;
        if msg.get("revision").and_then(Data::as_i64) != Some(revision)
            || dir.get("partial").and_then(Data::as_bool) == Some(true)
            || dir.get("error").and_then(Data::as_str).is_some()
        {
            return Err(CHANGED);
        }
        let folder = self.current(&path)?;
        let directory = identity(&folder)?;
        let action = msg.get("prepare").and_then(Data::as_str).ok_or(DENIED)?;
        let name = || leaf(msg.get("name").and_then(Data::as_str).ok_or(INVALID)?);
        let (source, target) = match action {
            "folder" => (None, name()?.to_owned()),
            "rename" => {
                let index = msg
                    .get("index")
                    .and_then(Data::as_i64)
                    .and_then(|i| usize::try_from(i).ok())
                    .and_then(|i| i.checked_sub(1))
                    .ok_or(CHANGED)?;
                let Some(Data::VirtualList(rows)) = dir.get("entries") else {
                    return Err(CHANGED);
                };
                let row = rows.get(index).ok_or(CHANGED)?;
                if ["symlink", "package", "provisional", "hidden"]
                    .iter()
                    .any(|key| row.get(key).and_then(Data::as_bool) == Some(true))
                {
                    return Err(DENIED);
                }
                let from = leaf(row.get("name").and_then(Data::as_str).ok_or(CHANGED)?)?;
                let item = source(&folder, from)?;
                let (dev, ino) = identity(&item)?;
                // Same Unix row identity as moonframe_fs::discover::mix.
                let id = (ino ^ dev.rotate_left(40)).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
                if row.get("id").and_then(Data::as_str) != Some(format!("{id:016x}").as_str()) {
                    return Err(CHANGED);
                }
                let to = name()?.to_owned();
                (
                    Some(Rename {
                        from: from.to_owned(),
                        to: to.clone(),
                        item,
                        directory,
                    }),
                    to,
                )
            },
            "undo" => {
                let last = self.undo.as_ref().ok_or(CHANGED)?;
                if last.directory != directory
                    || identity(&source(&folder, &last.to)?)? != identity(&last.item)?
                {
                    return Err(CHANGED);
                }
                let item = last.item.try_clone().map_err(|_| CHANGED)?;
                (
                    Some(Rename {
                        from: last.to.clone(),
                        to: last.from.clone(),
                        item,
                        directory,
                    }),
                    last.from.clone(),
                )
            },
            _ => return Err(DENIED),
        };
        let ticket = NEXT.fetch_add(1, Ordering::Relaxed);
        let reply = Data::map([
            ("review", ticket.into()),
            ("action", action.into()),
            ("directory", listing.path.clone().into()),
            (
                "from",
                source.as_ref().map_or(Data::Nil, |s| s.from.clone().into()),
            ),
            ("name", target.clone().into()),
        ]);
        self.pending = Some(Review {
            ticket,
            path,
            folder,
            revision,
            source,
            name: target,
            undo: action == "undo",
        });
        Ok(reply)
    }

    fn confirm(&mut self, listing: &Listing, ticket: &Data) -> Result<Data> {
        let review = self.pending.take().ok_or(CHANGED)?;
        if ticket.as_i64() != Some(review.ticket)
            || Path::new(&listing.path) != review.path
            || listing
                .directories
                .get(&listing.path)
                .and_then(|d| d.get("revision"))
                .and_then(Data::as_i64)
                != Some(review.revision)
            || identity(&self.current(&review.path)?)? != identity(&review.folder)?
        {
            return Err(CHANGED);
        }
        let dir = &review.folder;
        let failure = |e| {
            if e == rustix::io::Errno::EXIST {
                EXISTS
            } else {
                "Could not change this folder. Check your permissions."
            }
        };
        if let Some(rename) = review.source {
            if identity(&source(dir, &rename.from)?)? != identity(&rename.item)? {
                return Err(CHANGED);
            }
            fs::renameat_with(dir, &rename.from, dir, &rename.to, RenameFlags::NOREPLACE)
                .map_err(failure)?;
            self.undo = (!review.undo).then_some(rename);
        } else {
            fs::mkdirat(dir, &review.name, Mode::RWXU).map_err(failure)?;
        }
        Ok(Data::map([
            ("changed", review.name.into()),
            ("undoable", self.undo.is_some().into()),
        ]))
    }
}

impl Session {
    pub(super) fn change(&mut self, host: &Handle, msg: &Data) -> bool {
        let Some(changes) = &mut self.changes else {
            return false;
        };
        let prepare = msg.get("prepare").is_some();
        let confirm = msg.get("confirm");
        if prepare
            || ["cancel_change", "open_dir", "show_hidden", "sort", "filter"]
                .iter()
                .any(|k| msg.get(k).is_some())
        {
            changes.pending = None;
        }
        if !prepare && confirm.is_none() {
            return msg.get("cancel_change").is_some();
        }
        let Data::Map(fields) = msg else {
            return false;
        };
        let allowed: &[&str] = if confirm.is_some() {
            &["confirm"]
        } else {
            &["index", "name", "prepare", "revision"]
        };
        if fields.keys().any(|key| !allowed.contains(&key.as_str())) {
            changes.pending = None;
            host.send(&self.from, Data::map([("change_error", DENIED.into())]));
            return true;
        }
        let listing = self
            .listed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let answer = match confirm {
            Some(ticket) => changes.confirm(&listing, ticket),
            None => changes.prepare(&listing, msg),
        };
        let refresh = confirm.is_some() && answer.is_ok();
        let reply = answer.unwrap_or_else(|error| Data::map([("change_error", error.into())]));
        host.send(&self.from, reply);
        if refresh {
            self.fs.receive(
                &self.host,
                &self.from,
                Data::map([("refresh", true.into())]),
            );
        }
        true
    }
}
