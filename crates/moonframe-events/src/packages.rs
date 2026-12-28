//! Which plugins are on: the streams of one that was removed are kept, and not
//! offered.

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

/// How a package's folder is noted: as the app names it to the provider.
fn short(own: &Path, folder: &Path) -> String {
    let Ok(inside) = folder.strip_prefix(own) else {
        return folder.to_string_lossy().into_owned();
    };
    // Written the same on every system.
    let parts: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}
