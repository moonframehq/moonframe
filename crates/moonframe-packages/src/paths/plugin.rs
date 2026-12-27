//! The app a plugin's icon is drawn in: the one picked, as anyone would
//! have it.

use {
    super::{Folders, profile, resources},
    crate::packages,
    moonframe_core::Roots,
    serde::Deserialize,
    std::{
        fs,
        path::{Path, PathBuf},
    },
};

/// Optional plugins shipped with the starter app (`app/plugins.toml`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StarterPlugins {
    #[serde(default)]
    plugins: Vec<String>,
}

impl Folders {
    /// Those of [`Folders::bundled_plugins`] that are on until the user turns
    /// them off (`[app] plugins_on`).
    ///
    /// From an app's own folder, these are the ones its install reviewed
    /// ([`packages::App::plugins_that_are_on`]), never others.
    pub fn plugins_on(&self) -> Vec<PathBuf> {
        let Some(folder) = self.app() else {
            return Vec::new();
        };
        let Ok(Some(app)) = packages::App::read(&folder) else {
            return Vec::new();
        };
        if app.plugins_on.is_empty() {
            return Vec::new();
        }
        let Some(staged) = self.staged_plugins() else {
            return resolve_beside(&folder, app.plugins_that_are_on());
        };
        let mut folders = subdirs(&staged);
        folders.retain(|folder| {
            (folder.file_name())
                .is_some_and(|name| app.plugins_on.iter().any(|one| name == one.as_str()))
        });
        folders
    }

    /// The folder of the bundle this runs from that holds its plugins.
    fn staged_plugins(&self) -> Option<PathBuf> {
        let res = resources()?;
        if self.bundled.is_some() {
            return Some(res.join("bundle/plugins"));
        }
        let builtin = self.builtin.canonicalize().ok()?;
        let starter = self.profile.is_none() && builtin.starts_with(res.canonicalize().ok()?);
        starter.then(|| res.join("plugins"))
    }

    /// Optional plugins shipped with this app, off by default in Plugins….
    ///
    /// Inside a bundle (`Simple.app` or `Moonframe.app`), reads the staged
    /// plugin folders (`bundle/plugins/*` for a bundled profile app, or
    /// `plugins/*` for the starter bundle). Outside a bundle (running from a
    /// checkout), resolves the relative paths declared in the app's
    /// `moonframe.toml` (`[app] plugins`) or `app/plugins.toml`.
    pub fn bundled_plugins(&self) -> Vec<PathBuf> {
        if let Some(staged) = self.staged_plugins() {
            return subdirs(&staged);
        }
        if let Some(app) = self.app() {
            let paths = packages::App::read(&app)
                .ok()
                .flatten()
                .map(|manifest| manifest.plugins)
                .unwrap_or_default();
            return resolve_beside(&app, paths.iter());
        }
        if self.profile.is_none() {
            let list = self.builtin.join("plugins.toml");
            if let Ok(text) = fs::read_to_string(&list)
                && let Ok(parsed) = toml::from_str::<StarterPlugins>(&text)
            {
                return resolve_beside(&self.builtin, parsed.plugins.iter());
            }
        }
        Vec::new()
    }

    /// The app and what it requires, with the packages installed in `own`
    /// over them, and nothing else of the user's.
    pub fn roots_with(&self, own: &Path) -> Roots {
        let (Some(user), Some(name)) = (&self.user, &self.profile) else {
            return Self {
                user: Some(own.to_owned()),
                profile: None,
                ..self.clone()
            }
            .roots();
        };
        let theirs = profile(user, name);
        let mut layers = packages::plugins::needed_folders(&theirs);
        let mut app = packages::enabled_layers(&theirs, true).1;
        if let Some(bundled) = &self.bundled {
            layers.splice(0..0, bundled.packages.iter().cloned());
            app = Some(bundled.app.clone());
        }
        let needed = layers.clone();
        let picked = packages::enabled_layers(own, false).0;
        layers.extend(picked.iter().cloned());
        let roots = Roots::profile(
            self.builtin.clone(),
            layers,
            app.or_else(|| self.host.clone()),
            None,
            own.to_owned(),
        );
        // What the app brings is part of it; the plugin gets no permission.
        let roots = needed
            .iter()
            .fold(roots, |roots, folder| roots.trusting(folder));
        let shipped = self.shipped();
        let roots = packages::allow_replacing(roots, &theirs, &needed, &shipped);
        self.with_shipped(packages::allow_replacing(roots, own, &picked, &shipped))
    }
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

fn resolve_beside<'a>(base: &Path, sources: impl Iterator<Item = &'a String>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = sources
        .filter_map(|source| packages::beside(Some(base), source).ok().flatten())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}
