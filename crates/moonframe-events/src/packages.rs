//! Which package a mod comes from: a provider is told a mod's name only, and
//! a plugin may be removed and another take its name.

use {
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
        // The user's own lies over every package, and a later one over an
        // earlier.
        if brings(own, name) {
            return None;
        }
        let folder = self.folders.iter().rfind(|folder| brings(folder, name))?;
        Some(short(own, folder))
    }

    /// Where the mod `name`, which came from `package`, comes from now: there
    /// while that package is on, as of the last look, or from nowhere when the
    /// user has a mod of that name in its place. `None` if it is gone.
    pub(crate) fn now(&self, name: &str, package: &str) -> Option<String> {
        let Some(own) = self.own.as_deref() else {
            return Some(package.to_owned());
        };
        if brings(own, name) {
            return Some(String::new());
        }
        (self.folders.iter())
            .any(|folder| short(own, folder) == package)
            .then(|| package.to_owned())
    }
}

/// A package may be one mod, named as its folder.
fn brings(folder: &Path, name: &str) -> bool {
    folder.join("mods").join(name).is_dir()
        || (folder.ends_with(name) && folder.join("main.luau").is_file())
}

/// How a package's folder is noted.
fn short(own: &Path, folder: &Path) -> String {
    let short = folder.strip_prefix(own).unwrap_or(folder);
    short.to_string_lossy().into_owned()
}
