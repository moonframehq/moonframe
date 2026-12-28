//! Which package a mod comes from: a provider is told a mod's name only, and
//! a plugin may be removed and another take its name.

use {
    moonframe_core::Roots,
    moonframe_packages::{packages, paths},
    std::{
        path::{Path, PathBuf},
        time::SystemTime,
    },
};

/// The packages installed in the app's own folder, read again as its list
/// changes.
pub(crate) struct Packages {
    own: Option<PathBuf>,
    read: Option<Stamp>,
    folders: Vec<PathBuf>,
}

type Stamp = Option<(SystemTime, u64)>;

impl Packages {
    pub(crate) fn new(own: Option<PathBuf>) -> Self {
        Self {
            own,
            read: None,
            folders: Vec::new(),
        }
    }

    /// Those of the app that runs.
    pub(crate) fn of_this_app() -> Self {
        let user = paths::user_folder();
        Self::new(match moonframe_providers::profile() {
            Some(profile) => user.map(|user| paths::profile(&user, profile)),
            None => user,
        })
    }

    /// Whether what is installed changed since the last look.
    pub(crate) fn changed(&mut self) -> bool {
        let Some(own) = &self.own else {
            return false;
        };
        let stamp: Stamp = std::fs::metadata(own.join(packages::FILE))
            .ok()
            .and_then(|file| Some((file.modified().ok()?, file.len())));
        if self.read == Some(stamp) {
            return false;
        }
        self.folders = packages::enabled_layers(own, false).0;
        self.read = Some(stamp);
        true
    }

    /// The package the mod `name` comes from, as of the last look; `None` for
    /// one of the app's or the user's own.
    pub(crate) fn of(&self, name: &str) -> Option<String> {
        let own = self.own.as_deref()?;
        // The app's own way to find it: the user's lies over every package,
        // and a later one over an earlier.
        let folders = self.folders.iter().cloned();
        let roots = Roots::with_packages(own.to_owned(), folders, Some(own.to_owned()));
        let file = roots.mod_candidates(name).into_iter().next()?;
        // One folder may be in another: the deepest brought it.
        let folder = (self.folders.iter().map(PathBuf::as_path))
            .chain([own])
            .filter(|folder| file.starts_with(folder))
            .max_by_key(|folder| folder.components().count())?;
        (folder != own).then(|| short(own, folder))
    }

    /// Whether `package` is on, as of the last look.
    pub(crate) fn has(&self, package: &str) -> bool {
        let Some(own) = self.own.as_deref() else {
            return true;
        };
        self.folders
            .iter()
            .any(|folder| short(own, folder) == package)
    }
}

/// How a package's folder is noted.
fn short(own: &Path, folder: &Path) -> String {
    let Ok(inside) = folder.strip_prefix(own) else {
        return folder.to_string_lossy().into_owned();
    };
    // Written the same on every system.
    let parts: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}
