//! [`Allow::Within`](crate::allow::Allow::Within): a run that may look at
//! anything in the folder it works in and change only the paths the user
//! listed for its mod in provider.toml's `[settings] within`; anything else
//! (a command, a read elsewhere, an edit outside them) is refused without
//! asking. Commonplace's wiki runs use it to keep the agent to `wiki/`,
//! `index.md` and `log.md`:
//!
//! ```toml
//! allow  = { wiki = "within" }
//! within = { wiki = ["wiki/", "index.md", "log.md"] }
//! ```
//!
//! An entry ending in `/` is a folder (anything under it); any other is one
//! file. Entries are relative to the run's folder, with no `..`.

use {
    serde_json::Value,
    std::path::{Component, Path, PathBuf},
};

/// What a [`Allow::Within`](crate::allow::Allow::Within) run may change,
/// resolved against its folder.
#[derive(Clone, Debug, Default)]
pub(crate) struct Within {
    /// The run's folder, resolved: reads must stay in it.
    root: PathBuf,
    /// Folders it may change anything under.
    folders: Vec<PathBuf>,
    /// Files it may change.
    files: Vec<PathBuf>,
}

/// `[settings] within`, by mod: the paths each mod's runs may change.
pub(crate) fn settings(settings: &Value) -> Vec<(String, Vec<String>)> {
    settings
        .get("within")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(name, paths)| {
            let paths = paths
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|path| plain(path))
                .map(str::to_owned)
                .collect();
            (name.clone(), paths)
        })
        .collect()
}

/// Whether `path` is relative, with no `..` and nothing empty.
fn plain(path: &str) -> bool {
    let path = Path::new(path.trim_end_matches('/'));
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

impl Within {
    /// `mod`'s entries in `all`, against `cwd`. None when the mod has none:
    /// it may then change nothing.
    pub(crate) fn of(all: &[(String, Vec<String>)], owner: &str, cwd: &Path) -> Self {
        let root = cwd.canonicalize().unwrap_or_else(|_| cwd.to_owned());
        let mut within = Self {
            root: root.clone(),
            ..Self::default()
        };
        for path in all
            .iter()
            .filter(|(name, _)| name == owner)
            .flat_map(|(_, paths)| paths)
        {
            if let Some(folder) = path.strip_suffix('/') {
                within.folders.push(root.join(folder));
            } else {
                within.files.push(root.join(path));
            }
        }
        within
    }

    /// Whether `path` (relative to the run's folder, or absolute) is in it.
    pub(crate) fn reads(&self, path: &Path) -> bool {
        let Some(path) = self.place(path) else {
            return false;
        };
        path.starts_with(&self.root)
    }

    /// Whether `path` is one the run may change.
    pub(crate) fn writes(&self, path: &Path) -> bool {
        let Some(path) = self.place(path) else {
            return false;
        };
        self.files.contains(&path)
            || self.folders.iter().any(|folder| {
                path.strip_prefix(folder)
                    .is_ok_and(|rest| !rest.as_os_str().is_empty())
            })
    }

    /// `path` from the run's folder with links followed (a file being made
    /// goes by its nearest folder that exists); None with a `..`, or where a
    /// link points nowhere, since writing through it would make its target
    /// wherever that is.
    fn place(&self, path: &Path) -> Option<PathBuf> {
        if path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        {
            return None;
        }
        let path = self.root.join(path);
        for folder in path.ancestors() {
            let rest = path.strip_prefix(folder).ok()?;
            match folder.canonicalize() {
                Ok(real) => return Some(real.join(rest)),
                // Something is there (a dangling link) but leads nowhere.
                Err(_) if folder.symlink_metadata().is_ok() => return None,
                Err(_) => {},
            }
        }
        Some(path)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, serde_json::json};

    fn vault() -> (tempfile::TempDir, Within) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("wiki")).unwrap();
        std::fs::create_dir_all(dir.path().join("notes")).unwrap();
        let all = settings(&json!({ "within": {
            "wiki": ["wiki/", "index.md", "log.md", "../escape/", "/etc/"],
            "other": ["notes/"],
        } }));
        let within = Within::of(&all, "wiki", dir.path());
        (dir, within)
    }

    #[test]
    fn changes_only_the_listed_paths() {
        let (dir, within) = vault();
        assert!(within.writes(Path::new("wiki/Page.md")));
        assert!(within.writes(Path::new("wiki/new/Deep.md")));
        assert!(within.writes(Path::new("index.md")));
        assert!(within.writes(&dir.path().join("log.md")));
        assert!(!within.writes(Path::new("wiki")));
        assert!(!within.writes(Path::new("notes/Mine.md")));
        assert!(!within.writes(Path::new("inbox.md")));
        assert!(!within.writes(Path::new("wiki/../notes/Mine.md")));
        assert!(!within.writes(Path::new("../escape/x.md")));
        assert!(!within.writes(Path::new("/etc/passwd")));
    }

    #[test]
    fn reads_only_in_its_folder() {
        let (dir, within) = vault();
        assert!(within.reads(Path::new("notes/Mine.md")));
        assert!(within.reads(&dir.path().join("raw/x.md")));
        assert!(!within.reads(Path::new("/etc/passwd")));
        assert!(!within.reads(Path::new("../other")));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_a_listed_folder_is_not_in_it() {
        let (dir, within) = vault();
        std::os::unix::fs::symlink(dir.path().join("notes"), dir.path().join("wiki/sneak"))
            .unwrap();
        assert!(!within.writes(Path::new("wiki/sneak/Mine.md")));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_nowhere_is_not_a_new_file() {
        let (dir, within) = vault();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("made.md"),
            dir.path().join("wiki/Page.md"),
        )
        .unwrap();
        assert!(!within.writes(Path::new("wiki/Page.md")));
        assert!(!within.reads(Path::new("wiki/Page.md")));
        assert!(within.writes(Path::new("wiki/Other.md")));
    }

    #[test]
    fn a_mod_without_entries_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let within = Within::of(&[], "wiki", dir.path());
        assert!(!within.writes(Path::new("wiki/Page.md")));
    }
}
