//! Read only published files. Every traversed directory participates in the
//! completeness check, including container directories where folders can move.
use {
    super::FLAG_SEPARATOR,
    anyhow::{Context, Result, ensure},
    std::{
        collections::{BTreeMap, HashSet},
        fs::{self, File},
        path::{Component, Path, PathBuf},
    },
};

#[cfg(unix)]
fn unix_identity(m: &fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!("{}:{}", m.dev(), m.ino())
}

#[cfg(unix)]
fn unix_fingerprint(m: &fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!(
        "{}:{}:{}:{}",
        unix_identity(m),
        m.len(),
        m.mtime(),
        m.mtime_nsec()
    )
}

#[cfg(windows)]
fn open_windows_node(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    File::options()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(any(unix, windows)))]
fn fallback_stamp(m: &fs::Metadata) -> String {
    let modified = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{}:{modified}", m.len())
}

#[cfg(unix)]
pub(super) fn identity_of(path: &Path) -> Result<String> {
    Ok(unix_identity(&fs::symlink_metadata(path)?))
}

#[cfg(windows)]
pub(super) fn identity_of(path: &Path) -> Result<String> {
    let file = open_windows_node(path)?;
    let info = winapi_util::file::information(&file)?;
    Ok(format!(
        "{}:{}",
        info.volume_serial_number(),
        info.file_index()
    ))
}

#[cfg(not(any(unix, windows)))]
pub(super) fn identity_of(path: &Path) -> Result<String> {
    Ok(fallback_stamp(&fs::symlink_metadata(path)?))
}

#[cfg(unix)]
pub(super) fn fingerprint_of(path: &Path) -> Result<String> {
    Ok(unix_fingerprint(&fs::symlink_metadata(path)?))
}

#[cfg(windows)]
pub(super) fn fingerprint_of(path: &Path) -> Result<String> {
    let file = open_windows_node(path)?;
    fingerprint_file(&file)
}

#[cfg(not(any(unix, windows)))]
pub(super) fn fingerprint_of(path: &Path) -> Result<String> {
    Ok(fallback_stamp(&fs::symlink_metadata(path)?))
}

#[cfg(unix)]
pub(super) fn fingerprint_file(file: &File) -> Result<String> {
    Ok(unix_fingerprint(&file.metadata()?))
}

#[cfg(windows)]
pub(super) fn fingerprint_file(file: &File) -> Result<String> {
    let info = winapi_util::file::information(file)?;
    Ok(format!(
        "{}:{}:{}:{}",
        info.volume_serial_number(),
        info.file_index(),
        info.file_size(),
        info.last_write_time().unwrap_or(0)
    ))
}

#[cfg(not(any(unix, windows)))]
pub(super) fn fingerprint_file(file: &File) -> Result<String> {
    Ok(fallback_stamp(&file.metadata()?))
}

pub(super) struct Entry {
    pub path: PathBuf,
    pub folder: String,
    pub stem: String,
    pub flags: String,
    pub extension: String,
    pub fingerprint: String,
}

pub(super) struct Inventory {
    pub entries: Vec<Entry>,
    pub folders: BTreeMap<String, String>,
    directories: Vec<(PathBuf, String)>,
}

impl Inventory {
    pub fn read(root: &Path, device: &str) -> Result<Self> {
        let mut scan = Self {
            entries: Vec::new(),
            folders: BTreeMap::new(),
            directories: Vec::new(),
        };
        let meta = fs::symlink_metadata(root)?;
        ensure!(
            meta.is_dir() && identity_of(root)? == device,
            "Maildir root changed"
        );
        scan.visit(root, root)?;
        scan.validate()?;
        ensure!(
            identity_of(root)? == device,
            "Maildir root changed during scan"
        );
        Ok(scan)
    }

    pub fn validate(&self) -> Result<()> {
        for (path, stamp) in &self.directories {
            ensure!(
                fingerprint_of(path)? == *stamp,
                "Maildir changed during scan"
            );
        }
        Ok(())
    }

    fn directory(&mut self, path: &Path) -> Result<fs::ReadDir> {
        let meta = fs::symlink_metadata(path)?;
        ensure!(meta.is_dir(), "Expected Maildir directory");
        self.directories
            .push((path.to_owned(), fingerprint_of(path)?));
        Ok(fs::read_dir(path)?)
    }

    fn visit(&mut self, root: &Path, path: &Path) -> Result<()> {
        let mut children = Vec::new();
        let mut parts = HashSet::new();
        for entry in self.directory(path)? {
            let entry = entry?;
            let name = entry.file_name();
            if matches!(name.to_str(), Some("cur" | "new" | "tmp")) {
                ensure!(entry.file_type()?.is_dir(), "Invalid Maildir subdirectory");
                parts.insert(name);
            } else if entry.file_type()?.is_dir() {
                children.push(entry.path());
            }
        }
        if !parts.is_empty() {
            ensure!(
                parts.contains(std::ffi::OsStr::new("cur"))
                    && parts.contains(std::ffi::OsStr::new("new")),
                "Incomplete Maildir at {}",
                path.display()
            );
            let rel_parts: Vec<&str> = path
                .strip_prefix(root)?
                .components()
                .map(|component| match component {
                    Component::Normal(part) => {
                        part.to_str().context("Maildir folder name must be UTF-8")
                    },
                    _ => anyhow::bail!("Invalid Maildir relative path"),
                })
                .collect::<Result<_>>()?;
            let relative = rel_parts.join("/");
            let folder = if rel_parts.is_empty() {
                "INBOX".to_owned()
            } else {
                rel_parts
                    .iter()
                    .map(|part| {
                        part.strip_prefix('.')
                            .map_or_else(|| (*part).to_owned(), |s| s.replace('.', "/"))
                    })
                    .collect::<Vec<_>>()
                    .join("/")
            };
            ensure!(
                self.folders.insert(folder.clone(), relative).is_none(),
                "Ambiguous Maildir folder name"
            );
            let mut stems = HashSet::new();
            for subdir in ["cur", "new"] {
                for item in self.directory(&path.join(subdir))? {
                    let item = item?;
                    if !item.file_type()?.is_file()
                        || item.file_name().as_encoded_bytes().starts_with(b".")
                    {
                        continue;
                    }
                    let name = item
                        .file_name()
                        .into_string()
                        .map_err(|_| anyhow::anyhow!("Maildir filename must be UTF-8"))?;
                    let (stem, info) = name.split_once(FLAG_SEPARATOR).unwrap_or((&name, ""));
                    ensure!(
                        !stem.is_empty()
                            && !stem.contains(':')
                            && (!cfg!(windows) || !stem.contains(';'))
                            && stems.insert(stem.to_owned()),
                        "Ambiguous or unsupported Maildir filename"
                    );
                    let (flags, extension) =
                        info.find(',').map_or((info, ""), |n| info.split_at(n));
                    let item_path = item.path();
                    let meta = fs::symlink_metadata(&item_path)?;
                    ensure!(meta.is_file(), "Maildir entry changed");
                    self.entries.push(Entry {
                        fingerprint: fingerprint_of(&item_path)?,
                        path: item_path,
                        folder: folder.clone(),
                        stem: stem.into(),
                        flags: flags.into(),
                        extension: extension.into(),
                    });
                }
            }
        }
        for child in children {
            self.visit(root, &child)?;
        }
        Ok(())
    }
}

/// Distinguish a removed folder from a disconnected or partial directory.
pub(super) fn confirm_removed(root: &str, relative: &str) -> Result<()> {
    let mut path = PathBuf::from(root);
    for part in Path::new(relative).components() {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) => ensure!(meta.is_dir(), "Maildir folder path was replaced"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        }
    }
    anyhow::bail!(
        "Previously connected mailbox is incomplete: {}",
        path.display()
    )
}
