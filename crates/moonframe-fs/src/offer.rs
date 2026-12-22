//! Snapshot a Cabinet listing row or an OS file drop. Only the worker
//! touches disk. The drop path comes from the native event, never Luau.
//!
//! 1. On dispatch, [`WavOffer::selected`] checks the registered `file_exchange`
//!    owner, its single selection and the ticket against the provider's current
//!    listing. The ticket is `{revision}.{index}.{id}`: the list's revision, the
//!    row's 1-based index and its `id`. It grants nothing on its own.
//! 2. On a worker, [`WavOffer::snapshot`] consumes the offer, opens every path
//!    component without following symlinks, and compares the file with the
//!    listed row before and after reading at most `limit` bytes. It polls
//!    `cancelled` before each 32 KiB chunk.
//!
//! An observed change is [`Error::Stale`] and needs a fresh selection. The
//! checks compare metadata, so they cannot prove a coherent copy while another
//! process writes in place. Folders reached through a symlink are refused.
//! Requires the `desktop` feature on Unix; decoding the WAV is the receiver's job.
use {
    moonframe_core::{Data, Workspace},
    rustix::fs::{Mode, OFlags, open, openat},
    std::{
        fs::{File, Metadata},
        io::Read,
        os::unix::fs::MetadataExt,
        path::{Component, Path, PathBuf},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Denied,
    Stale,
    Unsupported,
    TooLarge,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp([u64; 7]);
impl Stamp {
    pub(crate) fn new(m: &Metadata) -> Self {
        Self([
            m.dev(),
            m.ino(),
            m.len(),
            m.mtime() as u64,
            m.mtime_nsec() as u64,
            m.ctime() as u64,
            m.ctime_nsec() as u64,
        ])
    }

    pub(crate) fn version(&self) -> String {
        format!("{:x?}", self.0)
    }
}

/// This short-lived handle stays in native host code.
pub struct WavOffer {
    path: PathBuf,
    version: String,
    revision: u64,
}

impl WavOffer {
    pub fn selected(ws: &Workspace, owner: &str, ticket: &str) -> Result<Self, Error> {
        let fs = ws.host_value("fs").ok_or(Error::Denied)?;
        if fs.get("file_exchange").and_then(Data::as_str) != Some(owner) {
            return Err(Error::Denied);
        }
        let slot = ws.slot(owner).ok_or(Error::Denied)?;
        let field = |name| slot.state_field(name).ok_or(Error::Stale);
        let Some(index) = field("index")?
            .as_i64()
            .and_then(|n| usize::try_from(n).ok())
        else {
            return Err(Error::Stale);
        };
        let revision = field("revision")?
            .as_i64()
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(Error::Stale)?;
        let selected = field("selected")?;
        let selected = selected.as_str().ok_or(Error::Stale)?;
        let Data::Map(group) = field("selection")? else {
            return Err(Error::Stale);
        };
        if group.len() != 1 || group.get(selected).and_then(Data::as_bool) != Some(false) {
            return Err(Error::Denied);
        }
        let dir = fs.get("path").and_then(Data::as_str).ok_or(Error::Stale)?;
        if field("current")?.as_str() != Some(dir) {
            return Err(Error::Stale);
        }
        let listing = fs
            .get("directories")
            .and_then(|d| d.get(dir))
            .ok_or(Error::Stale)?;
        Self::capture(listing, dir, selected, revision, index, ticket)
    }

    fn capture(
        listing: &Data,
        dir: &str,
        selected: &str,
        revision: u64,
        index: usize,
        ticket: &str,
    ) -> Result<Self, Error> {
        let Some(Data::VirtualList(rows)) = listing.get("entries") else {
            return Err(Error::Stale);
        };
        if rows.revision() != revision
            || listing.get("partial").and_then(Data::as_bool) != Some(false)
        {
            return Err(Error::Stale);
        }
        let pos = index.checked_sub(1).ok_or(Error::Stale)?;
        let row = rows.get(pos).ok_or(Error::Stale)?;
        let id = row.get("id").and_then(Data::as_str).ok_or(Error::Stale)?;
        let path = PathBuf::from(selected);
        // Only an expanded provider tree can vouch for a different source.
        // A selected path alone never authorizes browsing below this folder.
        let source = rows.field(pos, "wav_source");
        let parent = match source.as_ref() {
            Some(Data::String(folder)) => Path::new(folder),
            None => Path::new(dir),
            _ => return Err(Error::Stale),
        };
        if ticket != format!("{revision}.{index}.{id}")
            || row.get("path").and_then(Data::as_str) != Some(selected)
            || !path.is_absolute()
            || !parent.starts_with(dir)
            || path.components().any(|part| part == Component::ParentDir)
            || path.parent() != Some(parent)
        {
            return Err(Error::Stale);
        }
        let Some(Data::String(version)) = rows.field(pos, "wav_revision") else {
            return Err(Error::Unsupported);
        };
        Ok(Self {
            path,
            version,
            revision,
        })
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Reopen a native, host-retained Cabinet row on a worker. Both values
    /// must come from the same authorized listing (path and wav_revision),
    /// never from a client. No bytes are read until snapshot.
    pub fn listed(path: PathBuf, version: &str) -> Result<Self, Error> {
        let offer = Self::dropped(path)?;
        if offer.version != version {
            return Err(Error::Stale);
        }
        Ok(offer)
    }

    /// Called only on a worker for a single path supplied by a native drop.
    /// Unlike a Cabinet row there is no earlier file identity to compare.
    /// Pin the first open and use the same bounded snapshot checks thereafter.
    pub fn dropped(path: PathBuf) -> Result<Self, Error> {
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
        {
            return Err(Error::Unsupported);
        }
        let (_, meta) = Self::open_regular(&path)?;
        Ok(Self {
            path,
            version: Stamp::new(&meta).version(),
            revision: 1,
        })
    }

    fn open_regular(path: &Path) -> Result<(File, Metadata), Error> {
        let flags = OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::NONBLOCK;
        let directory = flags | OFlags::DIRECTORY;
        let mut fd = open("/", directory, Mode::empty()).map_err(|_| Error::Stale)?;
        let mut parts = path.components();
        if parts.next() != Some(Component::RootDir) {
            return Err(Error::Denied);
        }
        let mut parts = parts.peekable();
        while let Some(part) = parts.next() {
            let Component::Normal(name) = part else {
                return Err(Error::Denied);
            };
            let mode = if parts.peek().is_some() {
                directory
            } else {
                flags
            };
            fd = openat(&fd, name, mode, Mode::empty()).map_err(|_| Error::Stale)?;
        }
        let file = File::from(fd);
        let meta = file.metadata().map_err(|_| Error::Stale)?;
        if !meta.is_file() {
            return Err(Error::Denied);
        }
        Ok((file, meta))
    }

    fn verified(&self) -> Result<(File, u64), Error> {
        let (file, meta) = Self::open_regular(&self.path)?;
        if Stamp::new(&meta).version() != self.version {
            return Err(Error::Stale);
        }
        Ok((file, meta.len()))
    }

    /// Consume once on a worker. Re-open the name at the end to detect renames.
    pub fn snapshot(
        self,
        limit: usize,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<Vec<u8>, Error> {
        if cancelled() {
            return Err(Error::Cancelled);
        }
        let (mut file, len) = self.verified()?;
        let size = usize::try_from(len).map_err(|_| Error::TooLarge)?;
        if size > limit {
            return Err(Error::TooLarge);
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).map_err(|_| Error::TooLarge)?;
        let mut buf = [0; 32 * 1024];
        while bytes.len() < size {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let n = buf.len().min(size - bytes.len());
            file.read_exact(&mut buf[..n]).map_err(|_| Error::Stale)?;
            bytes.extend_from_slice(&buf[..n]);
        }
        if cancelled() {
            return Err(Error::Cancelled);
        }
        self.verified()?;
        Ok(bytes)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::{
            dir::scan,
            listing::{Cache, Options},
        },
        std::{fs, os::unix::fs::symlink},
    };

    #[test]
    fn native_drop_uses_the_original_file_and_checks_every_component() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let file = root.join("Café in spring.WAV");
        let read = |path| WavOffer::dropped(path)?.snapshot(5, || false);
        fs::write(&file, b"12345").unwrap();
        assert_eq!(read(file.clone()).unwrap(), b"12345");
        assert_eq!(read("relative.wav".into()), Err(Error::Unsupported));
        assert_eq!(read(root.join("other.pdf")), Err(Error::Unsupported));
        let sub = root.join("sub");
        fs::create_dir(&sub).unwrap();
        assert_eq!(read(sub.join("../Café in spring.WAV")), Err(Error::Denied));
        let link = root.join("link.wav");
        symlink(&file, &link).unwrap();
        assert!(read(link).is_err());
        symlink(&root, root.join("alias")).unwrap();
        assert!(read(root.join("alias/Café in spring.WAV")).is_err());
        let folder = root.join("directory.wav");
        fs::create_dir(&folder).unwrap();
        assert_eq!(read(folder), Err(Error::Denied));
        let offer = WavOffer::dropped(file.clone()).unwrap();
        fs::rename(&file, root.join("old.wav")).unwrap();
        fs::write(&file, b"54321").unwrap();
        assert_eq!(offer.snapshot(5, || false), Err(Error::Stale));
        fs::write(&file, b"123456").unwrap();
        assert_eq!(read(file), Err(Error::TooLarge));
    }

    #[test]
    fn one_revision_one_regular_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dir = root.to_str().unwrap();
        let file = root.join("Pacific.WAV");
        let name = file.to_str().unwrap();
        fs::write(&file, vec![3; 66000]).unwrap();
        let mut cache = Cache::default();
        cache.store(root.clone(), Ok(scan(&root, || false).unwrap()));
        let listing = cache.view(&root, &Options::default()).unwrap();
        let Some(Data::VirtualList(rows)) = listing.get("entries") else {
            panic!()
        };
        let rev = rows.revision();
        let row = rows.get(0).unwrap();
        let ticket = format!("{rev}.1.{}", row.get("id").unwrap().as_str().unwrap());
        let capture = || WavOffer::capture(&listing, dir, name, rev, 1, &ticket).unwrap();
        assert!(WavOffer::capture(&listing, dir, name, rev + 1, 1, &ticket).is_err());
        assert!(WavOffer::capture(&listing, dir, name, rev, 1, "wrong").is_err());
        assert_eq!(capture().snapshot(100, || false), Err(Error::TooLarge));
        let mut calls = 0;
        assert_eq!(
            capture().snapshot(66000, || {
                calls += 1;
                calls == 3
            }),
            Err(Error::Cancelled)
        );
        let bytes = capture().snapshot(66000, || false).unwrap();
        let pending = capture();
        let moved = root.join("old.wav");
        fs::rename(&file, &moved).unwrap();
        fs::write(&file, vec![4; 66000]).unwrap();
        assert_eq!(pending.snapshot(66000, || false), Err(Error::Stale));
        fs::remove_file(&file).unwrap();
        symlink(moved, &file).unwrap();
        assert_eq!(capture().snapshot(66000, || false), Err(Error::Stale));
        assert_eq!(bytes, vec![3; 66000]);
    }

    /// List `dir` and capture its first row, as a dispatch would.
    fn first(dir: &Path) -> Result<WavOffer, Error> {
        let mut cache = Cache::default();
        cache.store(dir.to_owned(), Ok(scan(dir, || false).unwrap()));
        let listing = cache.view(dir, &Options::default()).unwrap();
        let Some(Data::VirtualList(rows)) = listing.get("entries") else {
            panic!()
        };
        let (rev, row) = (rows.revision(), rows.get(0).unwrap());
        let text = |key| row.get(key).unwrap().as_str().unwrap().to_owned();
        let ticket = format!("{rev}.1.{}", text("id"));
        let dir = dir.to_str().unwrap();
        WavOffer::capture(&listing, dir, &text("path"), rev, 1, &ticket)
    }

    #[test]
    fn edits_in_place_before_or_during_a_read_are_stale() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let file = root.join("a.wav");
        fs::write(&file, vec![3; 66000]).unwrap();
        let pending = first(&root).unwrap();
        fs::write(&file, vec![4; 66001]).unwrap();
        assert_eq!(pending.snapshot(70000, || false), Err(Error::Stale));

        for len in [10, 70000] {
            fs::write(&file, vec![3; 66000]).unwrap();
            let mut calls = 0;
            let result = first(&root).unwrap().snapshot(70000, || {
                calls += 1;
                if calls == 3 {
                    fs::write(&file, vec![4; len]).unwrap();
                }
                false
            });
            assert_eq!(result, Err(Error::Stale), "rewritten to {len} bytes");
        }
    }

    #[test]
    fn only_regular_wavs_below_real_folders_are_offered() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let subdir = |name: &str| {
            let dir = root.join(name);
            fs::create_dir(&dir).unwrap();
            dir
        };
        let text = subdir("text");
        fs::write(text.join("a.txt"), b"x").unwrap();
        assert_eq!(first(&text).err(), Some(Error::Unsupported));
        let folder = subdir("folder");
        fs::create_dir(folder.join("a.wav")).unwrap();
        assert_eq!(first(&folder).err(), Some(Error::Unsupported));

        let real = subdir("real");
        fs::write(real.join("a.wav"), b"x").unwrap();
        assert_eq!(first(&real).unwrap().snapshot(1, || false), Ok(vec![b'x']));
        let links = subdir("links");
        symlink(real.join("a.wav"), links.join("a.wav")).unwrap();
        assert_eq!(first(&links).err(), Some(Error::Unsupported));
        let alias = root.join("alias");
        symlink(&real, &alias).unwrap();
        assert_eq!(
            first(&alias).unwrap().snapshot(1, || false),
            Err(Error::Stale)
        );
    }

    fn pick(app: &mut Workspace, path: &Path) -> String {
        let fs = app.host_value("fs").unwrap();
        let dir = fs.get("path").unwrap().as_str().unwrap();
        let listing = fs.get("directories").unwrap().get(dir).unwrap();
        let Some(Data::VirtualList(rows)) = listing.get("entries") else {
            panic!()
        };
        let selected = path.to_str().unwrap();
        let (pos, row) = (0..rows.len())
            .map(|i| (i, rows.get(i).unwrap()))
            .find(|(_, row)| row.get("path").and_then(Data::as_str) == Some(selected))
            .unwrap();
        assert!(row.get("wav_revision").is_none());
        assert!(row.get("wav_source").is_none());
        let id = row.get("id").unwrap().as_str().unwrap();
        let ticket = format!("{}.{}.{id}", rows.revision(), pos + 1);
        app.send(
            "browser",
            "browser",
            Data::map([
                ("pick", selected.into()),
                ("index", ((pos + 1) as i64).into()),
            ]),
        );
        assert!(app.problems().is_empty(), "{:?}", app.problems());
        ticket
    }

    #[test]
    fn expanded_view_binds_each_ticket_to_its_source_row() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let child = root.join("folder");
        let deep = child.join("album");
        fs::create_dir_all(&deep).unwrap();
        let mut provider = crate::Provider {
            active: root.clone(),
            home: root.clone(),
            ..Default::default()
        };
        provider.exchange.owner = Some("browser".into());
        provider
            .expand_rows(&serde_json::json!([child, deep]))
            .unwrap();
        for (dir, payload) in [(&root, "outer"), (&child, "child"), (&deep, "nested")] {
            fs::write(dir.join("track.wav"), payload).unwrap();
            provider
                .cache
                .store(dir.clone(), Ok(scan(dir, || false).unwrap()));
        }
        let mut app = crate::ui_tests::cabinet();
        app.set_host("fs", provider.snapshot());
        let capture = |ws: &Workspace, ticket: &str| WavOffer::selected(ws, "browser", ticket);
        let top = pick(&mut app, &root.join("track.wav"));
        assert_eq!(
            capture(&app, &top).unwrap().snapshot(20, || false).unwrap(),
            b"outer"
        );
        let nested = pick(&mut app, &deep.join("track.wav"));
        assert_eq!(capture(&app, &top).err(), Some(Error::Stale));
        assert_eq!(
            capture(&app, &nested)
                .unwrap()
                .snapshot(20, || false)
                .unwrap(),
            b"nested"
        );
        let pending = capture(&app, &nested).unwrap();
        provider.navigation.expanded.clear();
        app.set_host("fs", provider.snapshot());
        assert!(capture(&app, &nested).is_err());

        // The replacement link resolves to the very same inode. Following it
        // would pass a metadata-only check.
        let moved = root.join("moved");
        fs::rename(&child, &moved).unwrap();
        symlink(&moved, &child).unwrap();
        assert_eq!(pending.snapshot(20, || false), Err(Error::Stale));
    }

    #[test]
    fn expanded_sources_reject_partial_and_misplaced_rows() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let child = root.join("visible");
        let other = root.join("unexpanded");
        fs::create_dir(&child).unwrap();
        fs::create_dir(&other).unwrap();
        let file = other.join("track.wav");
        fs::write(&file, "wrong").unwrap();
        let mut provider = crate::Provider {
            active: root.clone(),
            home: root.clone(),
            ..Default::default()
        };
        provider.exchange.owner = Some("browser".into());
        provider.navigation.expanded.push(child.clone());
        provider
            .cache
            .store(root.clone(), Ok(scan(&root, || false).unwrap()));
        // A partial batch may already contain some completed, stamped rows.
        let partial = child.join("early.wav");
        fs::write(&partial, "early").unwrap();
        provider
            .cache
            .store_partial(child.clone(), scan(&child, || false).unwrap());
        let mut app = crate::ui_tests::cabinet();
        app.set_host("fs", provider.snapshot());
        let ticket = pick(&mut app, &partial);
        assert!(WavOffer::selected(&app, "browser", &ticket).is_err());

        // A real row from an unexpanded sibling cannot be exported through
        // the visible directory even though both are under the active root.
        provider
            .cache
            .store(child, Ok(scan(&other, || false).unwrap()));
        app.set_host("fs", provider.snapshot());
        let ticket = pick(&mut app, &file);
        assert_eq!(
            WavOffer::selected(&app, "browser", &ticket).err(),
            Some(Error::Stale)
        );
    }
}
