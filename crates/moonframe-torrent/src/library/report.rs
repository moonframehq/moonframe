use {
    crate::{
        format,
        library::{Entry, Snapshot},
    },
    serde_json::{Value, json},
    sha2::{Digest, Sha256},
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        io::{self, Read},
        path::{Path, PathBuf},
        sync::atomic::{AtomicBool, Ordering},
    },
};

#[derive(Default)]
pub(crate) struct Report {
    pub(crate) groups: BTreeMap<&'static str, Vec<Value>>,
    allocated: u64,
    shared: u64,
    reclaim: u64,
    skipped: usize,
    verified: bool,
    orphans: bool,
}

fn size(n: u64) -> String {
    format::size(i64::try_from(n).unwrap_or(i64::MAX))
}

impl Report {
    pub(crate) fn summary(&self) -> Value {
        let counts: BTreeMap<_, _> = self.groups.iter().map(|(k, v)| (k, v.len())).collect();
        json!({"allocated":size(self.allocated),"shared":size(self.shared),"reclaim":size(self.reclaim),
            "skipped":self.skipped,"counts":counts,"verified":self.verified,"orphans":self.orphans})
    }

    fn row(&mut self, group: &'static str, entry: &Entry, label: &str, detail: &str, bytes: u64) {
        let name = if matches!(group, "shared" | "matches") {
            let short = entry.hash.get(..8).unwrap_or(&entry.hash);
            format!("{} · {}", short, entry.name)
        } else {
            entry.name.clone()
        };
        self.groups.entry(group).or_default().push(json!({
            "hash": entry.hash, "name": name, "label": label,
            "detail": detail, "size": size(bytes)
        }));
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Identity {
    Path(PathBuf),
    #[cfg(unix)]
    Inode(u64, u64),
}

struct DiskFile {
    id: Identity,
    len: u64,
    bytes: u64,
    linked: bool,
}

fn inspect(root: &Path, name: &Path) -> io::Result<DiskFile> {
    // Reject symlinks at every level inside the engine's save directory.
    let mut path = root.to_path_buf();
    for part in name.components() {
        path.push(part);
        if fs::symlink_metadata(&path)?.is_symlink() {
            return Err(io::Error::other("Symlink"));
        }
    }
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_file() {
        return Err(io::Error::other("Not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(DiskFile {
            id: Identity::Inode(meta.dev(), meta.ino()),
            len: meta.len(),
            bytes: meta.blocks().saturating_mul(512),
            linked: meta.nlink() > 1,
        })
    }
    #[cfg(not(unix))]
    Ok(DiskFile {
        id: Identity::Path(path),
        len: meta.len(),
        bytes: meta.len(),
        linked: false,
    })
}

#[derive(Default)]
struct Usage {
    owners: BTreeSet<usize>,
    bytes: u64,
    linked: bool,
    path: PathBuf,
}

#[derive(Default)]
struct Content {
    bytes: u64,
    files: Vec<(u64, Identity, PathBuf)>,
    ready: bool,
    shared: bool,
    linked: bool,
}

fn digest(path: &Path, expected: u64, stop: &AtomicBool) -> io::Result<[u8; 32]> {
    let mut file = fs::File::open(path)?;
    let before = file.metadata()?;
    if !before.is_file() || before.len() != expected {
        return Err(io::Error::other("File changed"));
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    let mut read = 0u64;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(io::Error::other("Cancelled"));
        }
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        read += n as u64;
        hasher.update(&buffer[..n]);
    }
    if read != expected || before.modified()? != file.metadata()?.modified()? {
        return Err(io::Error::other("File changed"));
    }
    Ok(hasher.finalize().into())
}

/// Compare multisets, so a renamed file or a different root folder still
/// matches. Only read file contents when several complete layouts agree.
fn matches(
    snapshot: &Snapshot,
    contents: &[Content],
    report: &mut Report,
    stop: &AtomicBool,
) -> Option<()> {
    let mut layouts = BTreeMap::<Vec<u64>, Vec<usize>>::new();
    for (i, c) in contents.iter().enumerate() {
        if c.ready && c.files.iter().any(|f| f.0 > 0) {
            let mut sizes: Vec<_> = c.files.iter().map(|f| f.0).collect();
            sizes.sort_unstable();
            layouts.entry(sizes).or_default().push(i);
        }
    }
    let mut group = 0;
    for indices in layouts.values().filter(|v| v.len() > 1) {
        let mut identities = BTreeSet::new();
        for &i in indices {
            let mut ids: Vec<_> = contents[i].files.iter().map(|f| &f.1).collect();
            ids.sort_unstable();
            identities.insert(ids);
        }
        let same = identities.len() == 1;
        let mut verified = BTreeMap::new();
        let mut cache = BTreeMap::new();
        for &i in indices {
            let mut signatures = Vec::new();
            if !same && snapshot.verify {
                for (len, id, path) in &contents[i].files {
                    if stop.load(Ordering::Relaxed) {
                        return None;
                    }
                    let Some(hash) = cache
                        .entry(id)
                        .or_insert_with(|| digest(path, *len, stop).ok())
                    else {
                        break;
                    };
                    signatures.push(*hash);
                }
                if signatures.len() != contents[i].files.len() {
                    report.row(
                        "issues",
                        &snapshot.entries[i],
                        "Could not verify",
                        "Unreadable or changed during comparison",
                        0,
                    );
                    continue;
                }
                signatures.sort_unstable();
            }
            verified.entry(signatures).or_insert_with(Vec::new).push(i);
        }
        for members in verified.values().filter(|v| v.len() > 1) {
            group += 1;
            let status = if same && snapshot.local {
                "Same files"
            } else if same {
                "Same paths"
            } else if snapshot.verify {
                "SHA-256 match"
            } else {
                "Size match only"
            };
            for &i in members {
                let entry = &snapshot.entries[i];
                let tracker = &entry.trackers;
                report.row(
                    "matches",
                    entry,
                    &format!("#{group} · {status}"),
                    &if tracker.is_empty() {
                        entry.save_path.clone()
                    } else {
                        format!("{tracker} · {}", entry.save_path)
                    },
                    contents[i].bytes,
                );
            }
        }
    }
    Some(())
}

/// Look only in directories containing declared files. No descent into
/// unrelated folders, no hidden/temporary files, no symlinks.
fn untracked(
    dirs: BTreeSet<PathBuf>,
    used: &BTreeMap<Identity, Usage>,
    report: &mut Report,
    stop: &AtomicBool,
) -> Option<()> {
    let home = std::env::var_os("HOME").and_then(|p| fs::canonicalize(p).ok());
    for dir in dirs {
        if dir.parent().is_none() || home.as_ref() == Some(&dir) {
            continue;
        }
        let Ok(list) = fs::read_dir(&dir) else {
            report.skipped += 1;
            continue;
        };
        for item in list {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let Ok(item) = item else {
                report.skipped += 1;
                continue;
            };
            let name = item.file_name();
            let text = name.to_string_lossy();
            if text.starts_with('.')
                || text.ends_with(".!qB")
                || text.ends_with(".part")
                || text.ends_with(".torrent")
            {
                continue;
            }
            let Ok(file) = inspect(&dir, Path::new(&name)) else {
                continue;
            };
            if !file.linked && !used.contains_key(&file.id) {
                report.groups.entry("orphans").or_default().push(json!({
                    "name":text,"detail":dir.to_string_lossy(),"size":size(file.bytes),"label":"Untracked"
                }));
            }
        }
    }
    Some(())
}

pub(crate) fn scan(snapshot: Snapshot, stop: &AtomicBool) -> Option<Report> {
    let mut report = Report {
        verified: snapshot.verify,
        ..Report::default()
    };
    let mut used = BTreeMap::<Identity, Usage>::new();
    let mut dirs = BTreeSet::new();
    let mut contents = Vec::new();
    for (i, entry) in snapshot.entries.iter().enumerate() {
        let mut content = Content {
            ready: !entry.files.is_empty(),
            ..Content::default()
        };
        if entry.files.is_empty() {
            report.skipped += 1;
            report.row(
                "issues",
                entry,
                "No file list",
                "Check metadata or save path",
                0,
            );
        }
        let root = Path::new(&entry.save_path);
        for file in &entry.files {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let path = root.join(&file.name);
            let disk = if snapshot.local {
                match inspect(root, &file.name) {
                    Ok(disk) => disk,
                    Err(e) => {
                        content.ready = false;
                        let missing = e.kind() == io::ErrorKind::NotFound;
                        if !missing {
                            report.skipped += 1
                        }
                        if !missing || file.complete {
                            report.row(
                                "issues",
                                entry,
                                if missing {
                                    "Missing"
                                } else {
                                    "Cannot inspect"
                                },
                                &path.to_string_lossy(),
                                file.size,
                            );
                        }
                        continue;
                    },
                }
            } else {
                DiskFile {
                    id: Identity::Path(path.clone()),
                    len: file.size,
                    bytes: file.size,
                    linked: false,
                }
            };
            if !file.complete || disk.len != file.size {
                content.ready = false;
                if file.complete {
                    report.row(
                        "issues",
                        entry,
                        "Size changed",
                        &path.to_string_lossy(),
                        file.size,
                    );
                }
            }
            if snapshot.orphans
                && let Some(parent) = path.parent()
            {
                if let Ok(real) = parent.canonicalize() {
                    dirs.insert(real);
                } else {
                    report.skipped += 1;
                }
            }
            let usage = used.entry(disk.id.clone()).or_insert_with(|| Usage {
                bytes: disk.bytes,
                linked: disk.linked,
                path: path.clone(),
                ..Usage::default()
            });
            usage.owners.insert(i);
            content.files.push((file.size, disk.id, path));
        }
        contents.push(content);
    }
    for usage in used.values() {
        report.allocated = report.allocated.saturating_add(usage.bytes);
        let shared = usage.owners.len() > 1;
        if shared {
            report.shared = report.shared.saturating_add(usage.bytes);
        }
        for &i in &usage.owners {
            let c = &mut contents[i];
            c.bytes = c.bytes.saturating_add(usage.bytes);
            c.shared |= shared;
            c.linked |= usage.linked;
            if shared {
                report.row(
                    "shared",
                    &snapshot.entries[i],
                    &format!("{} torrents", usage.owners.len()),
                    &usage.path.to_string_lossy(),
                    usage.bytes,
                );
            }
        }
    }
    for (entry, c) in snapshot.entries.iter().zip(&contents) {
        let status = if c.shared {
            "Shared"
        } else if c.linked {
            "Hard linked"
        } else if !c.ready {
            "Incomplete"
        } else if !snapshot.local {
            "Declared size"
        } else if entry.eligible && report.skipped == 0 {
            "Reclaimable"
        } else {
            "Review"
        };
        if status == "Reclaimable" {
            report.reclaim = report.reclaim.saturating_add(c.bytes);
            report.row("reclaim", entry, status, &entry.save_path, c.bytes);
        }
        report.row("storage", entry, status, &entry.save_path, c.bytes);
    }
    matches(&snapshot, &contents, &mut report, stop)?;
    if snapshot.orphans && report.skipped == 0 {
        report.orphans = true;
        untracked(dirs, &used, &mut report, stop)?;
    }
    Some(report)
}
