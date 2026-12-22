//! Session-only undo for relocations. Never delete or overwrite to undo.
#[cfg(feature = "desktop")]
pub(crate) mod receipt;

use {
    crate::ops::{entry_exists, transfer::rename_exclusive},
    std::{
        collections::{HashMap, HashSet, VecDeque},
        fs,
        path::{Path, PathBuf},
        time::SystemTime,
    },
};

#[derive(Clone, PartialEq)]
pub(crate) struct Identity {
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    created: Option<SystemTime>,
    modified: SystemTime,
    len: u64,
}

impl Identity {
    pub(crate) fn read(path: &Path) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        let meta = fs::symlink_metadata(path).ok()?;
        let created = meta.created().ok();
        #[cfg(not(unix))]
        created?;
        Some(Self {
            #[cfg(unix)]
            dev: meta.dev(),
            #[cfg(unix)]
            ino: meta.ino(),
            created,
            modified: meta.modified().ok()?,
            len: meta.len(),
        })
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Folder {
    path: PathBuf,
    #[cfg(unix)]
    id: (u64, u64),
}

impl Folder {
    pub(super) fn of(item: &Path) -> Option<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        let path = item.parent()?.canonicalize().ok()?;
        #[cfg(unix)]
        let meta = fs::metadata(&path).ok()?;
        Some(Self {
            path,
            #[cfg(unix)]
            id: (meta.dev(), meta.ino()),
        })
    }
}

#[derive(Clone)]
struct Change {
    trash: bool,
    current: PathBuf,
    previous: PathBuf,
    identity: Identity,
    current_folder: Folder,
    previous_folder: Folder,
}

/// Why an item cannot go back without replacing or losing something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    // keep-sorted start
    /// The moved item was edited, replaced or removed.
    Changed,
    /// The system refused the move.
    #[cfg(feature = "desktop")]
    Failed,
    /// A folder on either side is no longer the same one.
    Folder,
    /// Something else now has the old name.
    Occupied,
    // keep-sorted end
}

impl Change {
    fn blocked(&self) -> Option<Blocked> {
        if Identity::read(&self.current).as_ref() != Some(&self.identity) {
            return Some(Blocked::Changed);
        }
        if entry_exists(&self.previous) {
            return Some(Blocked::Occupied);
        }
        (Folder::of(&self.previous).as_ref() != Some(&self.previous_folder)
            || Folder::of(&self.current).as_ref() != Some(&self.current_folder))
        .then_some(Blocked::Folder)
    }

    fn validate(&self) -> Result<(), String> {
        Err(match self.blocked() {
            None => return Ok(()),
            Some(Blocked::Occupied) => format!("Already exists: {}", self.previous.display()),
            Some(Blocked::Folder) => {
                format!("Folder changed: {}", self.previous_folder.path.display())
            },
            #[cfg(feature = "desktop")]
            Some(Blocked::Failed) => format!("Move failed: {}", self.current.display()),
            Some(Blocked::Changed) => {
                format!("Item changed or missing: {}", self.current.display())
            },
        })
    }

    /// Point the change the other way, once its item has moved.
    fn turn(&mut self) {
        std::mem::swap(&mut self.current, &mut self.previous);
        std::mem::swap(&mut self.current_folder, &mut self.previous_folder);
    }
}

/// Checkable inverses of moves just made, or none if any is irreversible.
fn changes(paths: &[(PathBuf, PathBuf)]) -> Option<Vec<Change>> {
    paths
        .iter()
        .map(|(old, new)| {
            let current_folder = Folder::of(new)?;
            let previous_folder = Folder::of(old)?;
            #[cfg(unix)]
            if current_folder.id.0 != previous_folder.id.0 {
                return None;
            }
            Some(Change {
                trash: false,
                identity: Identity::read(new)?,
                current_folder,
                previous_folder,
                current: new.clone(),
                previous: old.clone(),
            })
        })
        .collect::<Option<Vec<_>>>()
        .filter(|batch| !batch.is_empty())
}

#[derive(Default)]
pub(crate) struct History {
    undo: VecDeque<Vec<Change>>,
    redo: VecDeque<Vec<Change>>,
    trashed: VecDeque<Vec<Change>>,
}

impl History {
    pub(crate) fn boundary(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    pub(crate) fn trash_count(&self) -> usize {
        self.trashed.iter().map(Vec::len).sum()
    }

    pub(crate) fn put_back(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        let Some(batch) = self.trashed.back() else {
            return Err("No Trash items from this session".into());
        };
        let selected = if paths.is_empty() {
            batch.clone()
        } else {
            let mut available: HashMap<_, _> = self
                .trashed
                .iter()
                .flatten()
                .map(|item| (&item.current, item))
                .collect();
            paths
                .iter()
                .map(|path| {
                    available
                        .remove(path)
                        .cloned()
                        .ok_or_else(|| format!("No original location for {}", path.display()))
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        for change in &selected {
            change.validate()?;
        }
        let mut restored = HashSet::new();
        let result = selected.into_iter().try_for_each(|change| {
            change.validate()?;
            rename_exclusive(&change.current, &change.previous).map_err(|e| {
                format!(
                    "{} restored. {}: {e}",
                    restored.len(),
                    change.current.display()
                )
            })?;
            restored.insert(change.current);
            Ok(())
        });
        if !restored.is_empty() {
            self.boundary();
            forget(&mut self.trashed, &restored);
        }
        result
    }

    pub(crate) fn record_trash(&mut self, paths: &[(PathBuf, PathBuf)]) -> Result<(), String> {
        self.record(paths);
        let batch = self
            .undo
            .back_mut()
            .ok_or("Moved to Trash, but could not verify the recovery location")?;
        for change in batch.iter_mut() {
            change.trash = true;
        }
        self.trashed.push_back(batch.clone());
        if self.trashed.len() > 32 {
            self.trashed.pop_front();
        }
        Ok(())
    }

    /// A new write is a history boundary unless we can reverse it safely.
    pub(crate) fn record(&mut self, paths: &[(PathBuf, PathBuf)]) {
        self.redo.clear();
        let Some(batch) = changes(paths) else {
            self.undo.clear();
            return;
        };
        self.undo.push_back(batch);
        if self.undo.len() > 32 {
            self.undo.pop_front();
        }
    }

    pub(crate) fn replay(&mut self, redo: bool) -> Result<(), String> {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let batch = from.back_mut().ok_or(if redo {
            "Nothing to redo"
        } else {
            "Nothing to undo"
        })?;
        for change in batch.iter() {
            change.validate()?;
        }
        let mut done = Vec::new();
        let mut result = Ok(());
        while let Some(change) = batch.last() {
            if let Err(error) = change.validate().and_then(|()| {
                rename_exclusive(&change.current, &change.previous)
                    .map_err(|e| format!("{}: {e}", change.current.display()))
            }) {
                result = Err(format!(
                    "{} items restored before failure: {error}",
                    done.len()
                ));
                break;
            }
            if let Some(mut change) = batch.pop() {
                change.turn();
                done.push(change);
            }
        }
        if batch.is_empty() {
            from.pop_back();
        }
        if done.first().is_some_and(|change| change.trash) {
            if redo {
                self.trashed.push_back(done.clone());
                if self.trashed.len() > 32 {
                    self.trashed.pop_front();
                }
            } else {
                let restored = done.iter().map(|change| change.previous.clone()).collect();
                forget(&mut self.trashed, &restored);
            }
        }
        if !done.is_empty() {
            to.push_back(done);
        }
        result
    }
}

fn forget(batches: &mut VecDeque<Vec<Change>>, paths: &HashSet<PathBuf>) {
    for batch in batches.iter_mut() {
        batch.retain(|item| !paths.contains(&item.current));
    }
    batches.retain(|batch| !batch.is_empty());
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        crate::ops::{history::History, move_into},
        std::fs,
    };

    #[cfg(unix)]
    #[test]
    fn undo_refuses_recreated_parent() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("old");
        fs::create_dir(&parent).unwrap();
        let old = parent.join("file");
        let new = root.path().join("file");
        fs::write(&old, b"original").unwrap();
        fs::rename(&old, &new).unwrap();
        let mut history = History::default();
        history.record(&[(old.clone(), new.clone())]);
        fs::rename(&parent, root.path().join("renamed")).unwrap();
        fs::create_dir(&parent).unwrap();
        assert!(history.replay(false).is_err());
        assert!(new.is_file());
        assert!(!old.exists());
    }

    #[test]
    fn undo_redo_use_actual_collision_names_and_protect_replacements() {
        let root = tempfile::tempdir().unwrap();
        let dst = root.path().join("dst");
        fs::create_dir(&dst).unwrap();
        let a = root.path().join("a");
        let b = root.path().join("b");
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        fs::write(dst.join("a"), b"occupied").unwrap();
        let mut changes = Vec::new();
        move_into(&[a.clone(), b.clone()], &dst, &mut changes).unwrap();
        let mut history = History::default();
        history.record(&changes);
        fs::write(&a, b"block").unwrap();
        assert!(history.replay(false).is_err());
        assert!(!b.exists());
        assert_eq!(fs::read(&a).unwrap(), b"block");
        fs::remove_file(&a).unwrap();
        history.replay(false).unwrap();
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(fs::read(&b).unwrap(), b"b");
        history.replay(true).unwrap();
        assert_eq!(fs::read(dst.join("a 2")).unwrap(), b"a");
        assert_eq!(fs::read(dst.join("a")).unwrap(), b"occupied");
        fs::write(dst.join("b"), b"edited").unwrap();
        assert!(history.replay(false).is_err());
        assert!(!a.exists());
    }
}
