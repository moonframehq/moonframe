//! A versioned tuple format, without optional or ignored fields. One
//! immutable document per app. A separate lock survives atomic replacement.
use {
    super::{Error, Profile, Result, Snapshot},
    moonframe_core::{
        SemanticAction,
        personal::{Change, Conflict, Key, Property, Value},
    },
    std::{
        fs::{self, File, OpenOptions},
        io::{ErrorKind, Read, Write},
        path::{Path, PathBuf},
    },
};

const VERSION: u8 = 1;
const MAX_BYTES: u64 = 64 * 1024;
type Row = (String, String, String, String, String, String);
type Document = (u8, String, u64, Vec<Row>);

fn token(value: Value) -> String {
    match value {
        Value::Gap(space) | Value::Padding(space) => space.name().into(),
        Value::Weight(weight) => weight.name().into(),
        Value::StyleGap(px) => format!("style:{px}"),
    }
}

fn encode(change: &Change) -> Row {
    let key = &change.key;
    let name = match key.property {
        Property::Gap => "gap",
        Property::LabelWeight => "label_weight",
        Property::Padding => "padding",
    };
    (
        key.owner.clone(),
        key.target.action.clone(),
        key.target.id.clone(),
        name.into(),
        token(change.expected),
        token(change.desired),
    )
}

fn decode((owner, action, id, name, expected, desired): Row) -> Result<Change> {
    let property = match name.as_str() {
        "gap" => Property::Gap,
        "label_weight" => Property::LabelWeight,
        "padding" => Property::Padding,
        _ => return Err(Error::InvalidFile),
    };
    let expected = match expected.strip_prefix("style:") {
        Some(number) if property == Property::Gap => {
            Value::StyleGap(number.parse().map_err(|_| Error::InvalidFile)?)
        },
        _ => property.parse(&expected).ok_or(Error::InvalidFile)?,
    };
    Ok(Change {
        key: Key {
            owner,
            target: SemanticAction { action, id },
            property,
        },
        expected,
        desired: property.parse(&desired).ok_or(Error::InvalidFile)?,
    })
}

// The state root and its ancestors are trusted host paths. Reject links,
// non-regular entries and loose permissions inside our private directory.
fn exists(path: &Path, directory: bool) -> Result<bool> {
    let info = match path.symlink_metadata() {
        Ok(info) => info,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    if !(if directory {
        info.is_dir()
    } else {
        info.is_file()
    }) {
        return Err(Error::InvalidFile);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if info.mode() & 0o077 != 0 || (!directory && info.nlink() != 1) {
            return Err(Error::InvalidFile);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if info.file_attributes() & 0x400 != 0 {
            return Err(Error::InvalidFile);
        }
    }
    Ok(true)
}

impl Profile {
    fn folder(&self) -> PathBuf {
        self.directory.join("personal-ui")
    }

    pub(super) fn path(&self) -> PathBuf {
        // Keep case-sensitive IDs distinct on case-insensitive filesystems.
        use std::fmt::Write as _;
        let mut name = String::from("app-");
        for byte in self.app.bytes() {
            let _ = write!(name, "{byte:02x}");
        }
        self.folder().join(format!("{name}.json"))
    }

    pub(super) fn read(&self) -> Result<Snapshot> {
        let path = self.path();
        if !exists(&self.folder(), true)? || !exists(&path, false)? {
            return self.snapshot(0, Vec::new());
        }
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::InvalidFile);
        }
        let (version, app, revision, rows): Document =
            serde_json::from_slice(&bytes).map_err(|_| Error::InvalidFile)?;
        if version != VERSION || app != self.app || revision == 0 {
            return Err(Error::InvalidFile);
        }
        let changes = rows.into_iter().map(decode).collect::<Result<_>>()?;
        self.snapshot(revision, changes)
            .map_err(|_| Error::InvalidFile)
    }

    fn lock(&self) -> Result<File> {
        let dir = self.folder();
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            builder.mode(0o700);
            options.mode(0o600);
        }
        builder.create(&dir)?;
        if !exists(&dir, true)? {
            return Err(Error::InvalidFile);
        }
        let path = self.path().with_extension("lock");
        exists(&path, false)?;
        let lock = options.open(path)?;
        lock.lock()?;
        Ok(lock)
    }
}

impl Snapshot {
    pub(super) fn publish(&self, next: &Self) -> Result<()> {
        let doc: Document = (
            VERSION,
            self.profile.app.clone(),
            next.revision,
            next.changes().iter().map(encode).collect(),
        );
        let bytes = serde_json::to_vec(&doc).map_err(|_| Error::InvalidFile)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(Error::InvalidFile);
        }
        let _lock = self.profile.lock()?;
        if self.profile.read()?.layer != self.layer {
            return Err(Conflict::Stale.into());
        }
        let folder = self.profile.folder();
        // The first save may have created personal-ui. Flush its entry in
        // the trusted state root even if another writer created it for us.
        #[cfg(unix)]
        File::open(&self.profile.directory)?.sync_all()?;
        let mut staged = tempfile::NamedTempFile::new_in(&folder)?;
        staged.write_all(&bytes)?;
        staged.as_file().sync_all()?;
        staged.persist(self.profile.path()).map_err(|e| e.error)?;
        // Keep the app lock through the rename's durability barrier. A
        // failure here means the new revision may already be visible.
        #[cfg(unix)]
        File::open(folder)?.sync_all()?;
        Ok(())
    }
}
