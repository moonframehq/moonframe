//! A path's spellings on a case-insensitive, normalizing disk (macOS):
//! `wiki/Page.md` opens `wiki/page.md`, an NFD name its NFC twin. A run
//! that writes a page under another spelling than history holds it by
//! changes that page, so it is judged as that page, by its recorded name.
//! Which recorded path a name opens is asked of the disk (the same file,
//! never through a link), as well as worked out from the name.

use {
    crate::{Error, History},
    std::{
        collections::{HashMap, HashSet},
        fs,
        path::Path,
    },
    unicode_normalization::UnicodeNormalization,
};

/// The paths a run's start commit holds, and which of them each name on
/// disk opens.
pub(super) struct Spellings<'a> {
    root: &'a Path,
    held: HashSet<String>,
}

/// `path` folded as a case-insensitive, normalizing disk may: decomposed,
/// cased up then down (`ß` and `ẞ` as `ss`), composed again.
fn folded(path: &str) -> String {
    let cased = path.nfd().collect::<String>().to_uppercase().to_lowercase();
    cased.nfc().collect()
}

/// The one file `path` under `root` names: its device and inode, when it
/// is a plain file or folder (not a link) with no other name (a hard link
/// is another page, not another spelling of one).
#[cfg(unix)]
fn file_of(root: &Path, path: &str) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(root.join(path)).ok()?;
    let plain = meta.is_dir() || (meta.is_file() && meta.nlink() == 1);
    plain.then(|| (meta.dev(), meta.ino()))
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
            held: history.paths_at(head)?.into_iter().collect(),
        }))
    }

    /// Each held path's file as the disk has it now.
    fn files(&self) -> HashMap<(u64, u64), &str> {
        self.held
            .iter()
            .filter_map(|known| Some((file_of(self.root, known)?, known.as_str())))
            .collect()
    }

    /// The held paths a disk may take for `path`: itself, any of the same
    /// folded name, and the one it opens on disk now.
    pub(super) fn of(&self, path: &str) -> Vec<String> {
        let want = folded(path);
        let mut out: Vec<String> = self
            .held
            .iter()
            .filter(|known| folded(known) == want)
            .cloned()
            .collect();
        if let Some(file) = file_of(self.root, path)
            && let Some(known) = self.files().get(&file)
            && !out.iter().any(|held| held == known)
        {
            out.push((*known).to_string());
        }
        out
    }

    /// The held path of the same folded name that `path` opens on disk,
    /// however many names the file has: a case or Unicode alias is always
    /// the recorded page. Where the disk cannot say which file a name
    /// opens, the same folded name is taken as the same file, as such a
    /// disk (Windows) does.
    fn alias(&self, path: &str) -> Option<&str> {
        let want = folded(path);
        let meta = fs::symlink_metadata(self.root.join(path)).ok()?;
        if meta.file_type().is_symlink() {
            return None;
        }
        self.held.iter().map(String::as_str).find(|known| {
            folded(known) == want
                && fs::symlink_metadata(self.root.join(known)).is_ok_and(|held| same(&held, &meta))
                && !distinct(self.root, path, known)
        })
    }

    /// The run's changed `paths`, each by the name history holds it under:
    /// one the commit does not hold, that is on disk the very file it holds
    /// under another name, is that page, and every part of its name on disk
    /// is made the recorded one again, so it is judged (and taken back) as
    /// the page it changed, never as a new one. A name the disk will not
    /// take back fails the run rather than leave the agent's for the sweep.
    pub(super) fn recorded(&self, paths: Vec<String>) -> Result<Vec<String>, Error> {
        let files = self.files();
        let mut out: Vec<String> = Vec::with_capacity(paths.len());
        for path in paths {
            let known = if self.held.contains(&path) {
                None
            } else {
                file_of(self.root, &path)
                    .and_then(|file| files.get(&file).copied())
                    .or_else(|| self.alias(&path))
            };
            let path = match known {
                Some(known) => {
                    respell(self.root, known)?;
                    known.to_string()
                },
                None => path,
            };
            if !out.contains(&path) {
                out.push(path);
            }
        }
        Ok(out)
    }
}

/// Whether `a` and `b` under `root` are two entries on disk: at the first
/// part where they differ, the folder both share lists each spelling as an
/// entry of its own. A case-insensitive disk lists a file or folder by one
/// name only, so both listed are two pages (hard links of one file among
/// them), never two spellings of one.
fn distinct(root: &Path, a: &str, b: &str) -> bool {
    let mut parent = root.to_path_buf();
    for (x, y) in a.split('/').zip(b.split('/')) {
        if x != y {
            return fs::read_dir(&parent).is_ok_and(|entries| {
                let names: Vec<_> = entries
                    .filter_map(Result::ok)
                    .map(|e| e.file_name())
                    .collect();
                let listed = |name: &str| names.iter().any(|n| n.to_str() == Some(name));
                listed(x) && listed(y)
            });
        }
        parent.push(x);
    }
    // One is the other, or a folder of it: not two spellings of one page.
    a.split('/').count() != b.split('/').count()
}

/// Names each part of `known` under `root` on disk as `known` spells it:
/// a part spelt otherwise is the entry that is the same plain file or
/// folder (links are never followed), renamed, then checked.
fn respell(root: &Path, known: &str) -> Result<(), Error> {
    let fail = |why: &str| Error::Invalid(format!("{known}: {why}"));
    let mut parent = root.to_path_buf();
    for part in known.split('/') {
        let want = parent.join(part);
        let target = fs::symlink_metadata(&want)?;
        if target.file_type().is_symlink() {
            return Err(fail("a link on the way"));
        }
        let names: Vec<_> = fs::read_dir(&parent)?.filter_map(Result::ok).collect();
        let spelt = names
            .iter()
            .any(|entry| entry.file_name().to_str() == Some(part));
        let alike = names
            .iter()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| folded(name) == folded(part))
            })
            .count();
        if alike > 1 {
            // Two entries of names alike: which is the page is not ours to say.
            return Err(fail("two entries on disk have names like it"));
        }
        if !spelt {
            // The same file, under a name that folds as this part does
            // first (one of several hard links' names is not a spelling).
            let is_target = |entry: &&fs::DirEntry| {
                entry
                    .metadata()
                    .is_ok_and(|meta| !meta.file_type().is_symlink() && same(&meta, &target))
            };
            let named = |entry: &&fs::DirEntry| {
                entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| folded(name) == folded(part))
            };
            let found = names
                .iter()
                .find(|entry| named(entry) && is_target(entry))
                .or_else(|| cfg!(unix).then(|| names.iter().find(is_target)).flatten());
            let Some(entry) = found else {
                return Err(fail("not found on disk"));
            };
            fs::rename(entry.path(), &want)?;
            let now: Vec<_> = fs::read_dir(&parent)?
                .filter_map(Result::ok)
                .map(|entry| entry.file_name())
                .collect();
            let renamed = now.iter().any(|name| name.to_str() == Some(part));
            if !renamed || now.contains(&entry.file_name()) {
                return Err(fail("the disk keeps another spelling of it"));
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
    true
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn two_names_listed_are_two_entries() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::write(root.join("page.md"), "x").unwrap();
        fs::hard_link(root.join("page.md"), root.join("copy.md")).unwrap();
        assert!(distinct(root, "page.md", "copy.md"));
        assert!(!distinct(root, "page.md", "page.md"));
        if root.join("PAGE.md").exists() {
            // One entry, opened by either spelling, its folder's included.
            assert!(!distinct(root, "page.md", "PAGE.md"));
            fs::create_dir(root.join("sub")).unwrap();
            fs::write(root.join("sub/page.md"), "y").unwrap();
            fs::hard_link(root.join("sub/page.md"), root.join("sub/other.md")).unwrap();
            assert!(!distinct(root, "Sub/page.md", "sub/page.md"));
            assert!(distinct(root, "sub/other.md", "sub/page.md"));
        }
    }
}
