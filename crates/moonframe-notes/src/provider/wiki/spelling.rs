//! A path's spellings on a case-insensitive, normalizing disk (macOS):
//! `wiki/Page.md` opens `wiki/page.md`, an NFD name its NFC twin. A run
//! that writes a page under another spelling than history holds it by
//! changes that page, so it is judged as that page, by its recorded name.
//! Which recorded path a name opens is asked of the disk (the same file),
//! not worked out from the name: no folding of ours matches every disk's.

use {
    crate::{Error, History},
    std::{collections::HashMap, fs, path::Path},
    unicode_normalization::UnicodeNormalization,
};

/// The paths a run's start commit holds, and which of them each name on
/// disk opens.
pub(super) struct Spellings<'a> {
    root: &'a Path,
    held: Vec<String>,
    /// Each held path's file on disk, read once when first needed.
    files: Option<HashMap<(u64, u64), String>>,
}

/// `path` folded for a disk the file identity cannot be asked of.
fn folded(path: &str) -> String {
    path.nfc().collect::<String>().to_lowercase()
}

/// The file `path` under `root` opens: its device and inode.
#[cfg(unix)]
fn file_of(root: &Path, path: &str) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(root.join(path)).ok()?;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn file_of(_root: &Path, _path: &str) -> Option<(u64, u64)> {
    None
}

impl<'a> Spellings<'a> {
    /// The spellings of `head`'s paths under `root`; none without a head.
    pub(super) fn new(
        root: &'a Path,
        history: &History,
        head: &Option<String>,
    ) -> Result<Option<Self>, Error> {
        let Some(head) = head else {
            return Ok(None);
        };
        Ok(Some(Self {
            root,
            held: history.paths_at(head)?,
            files: None,
        }))
    }

    /// The held path that is the file `path` opens on disk, when there is
    /// one under another name.
    fn same_file(&mut self, path: &str) -> Option<String> {
        let file = file_of(self.root, path)?;
        let (root, held) = (self.root, &self.held);
        let files = self.files.get_or_insert_with(|| {
            held.iter()
                .filter_map(|known| Some((file_of(root, known)?, known.clone())))
                .collect()
        });
        files.get(&file).filter(|known| *known != path).cloned()
    }

    /// The held paths a disk may take for `path`: itself, the one it opens
    /// on disk, and (for a disk that cannot be asked) the same name folded.
    pub(super) fn of(&mut self, path: &str) -> Vec<String> {
        let want = folded(path);
        let mut out: Vec<String> = self
            .held
            .iter()
            .filter(|known| folded(known) == want)
            .cloned()
            .collect();
        if let Some(known) = self.same_file(path)
            && !out.contains(&known)
        {
            out.push(known);
        }
        out
    }

    /// The run's changed `paths`, each by the name history holds it under:
    /// one the commit does not hold, that is on disk a file it holds under
    /// another name, is that page, and every part of its name on disk is
    /// made the recorded one again, so it is judged (and taken back) as the
    /// page it changed, never as a new one. A name the disk will not take
    /// back fails the run rather than leave the agent's for the sweep.
    pub(super) fn recorded(&mut self, paths: Vec<String>) -> Result<Vec<String>, Error> {
        let mut out: Vec<String> = Vec::with_capacity(paths.len());
        for path in paths {
            let path = if self.held.contains(&path) {
                path
            } else if let Some(known) = self.same_file(&path) {
                respell(self.root, &known)?;
                known
            } else {
                path
            };
            if !out.contains(&path) {
                out.push(path);
            }
        }
        Ok(out)
    }
}

/// Names each part of `known` under `root` on disk as `known` spells it:
/// the entry each part opens is renamed when spelt otherwise, then checked.
fn respell(root: &Path, known: &str) -> Result<(), Error> {
    let mut parent = root.to_path_buf();
    for part in known.split('/') {
        let want = parent.join(part);
        let file = fs::metadata(&want)?;
        let mut found = None;
        for entry in fs::read_dir(&parent)? {
            let entry = entry?;
            if same(&fs::metadata(entry.path())?, &file) {
                found = Some(entry.file_name());
                break;
            }
        }
        let Some(name) = found else {
            return Err(Error::Invalid(format!("{known}: not found on disk")));
        };
        if name.to_str() != Some(part) {
            fs::rename(parent.join(&name), &want)?;
            let renamed = fs::read_dir(&parent)?
                .filter_map(Result::ok)
                .any(|entry| entry.file_name().to_str() == Some(part));
            if !renamed {
                return Err(Error::Invalid(format!(
                    "{known}: the disk keeps another spelling of it"
                )));
            }
        }
        parent = want;
    }
    Ok(())
}

/// Whether two files' metadata are one file.
#[cfg(unix)]
fn same(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same(_a: &fs::Metadata, _b: &fs::Metadata) -> bool {
    false
}
