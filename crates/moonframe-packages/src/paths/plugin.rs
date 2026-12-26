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
    pub fn plugins_on(&self) -> Vec<PathBuf> {
        let on = self
            .manifest()
            .map(|app| app.plugins_on)
            .unwrap_or_default();
        if on.is_empty() {
            return Vec::new();
        }
        let mut folders = self.bundled_plugins();
        folders.retain(|folder| {
            (folder.file_name()).is_some_and(|name| on.iter().any(|one| name == one.as_str()))
        });
        folders
    }

    /// Optional plugins shipped with this app, off by default in Plugins….
    ///
    /// Inside a bundle (`Simple.app` or `Moonframe.app`), reads the staged
    /// plugin folders (`bundle/plugins/*` for a bundled profile app, or
    /// `plugins/*` for the starter bundle). Outside a bundle (running from a
    /// checkout), resolves the relative paths declared in the app's
    /// `moonframe.toml` (`[app] plugins`) or `app/plugins.toml`.
    pub fn bundled_plugins(&self) -> Vec<PathBuf> {
        if let Some(res) = resources() {
            let bundled_dir = if self.bundled.is_some() {
                Some(res.join("bundle/plugins"))
            } else if self.profile.is_none()
                && self
                    .builtin
                    .canonicalize()
                    .ok()
                    .zip(res.canonicalize().ok())
                    .is_some_and(|(builtin, res)| builtin.starts_with(&res))
            {
                Some(res.join("plugins"))
            } else {
                None
            };
            if let Some(dir) = bundled_dir {
                return subdirs(&dir);
            }
        }
        if let Some(app) = self.app() {
            let paths = packages::App::read(&app)
                .ok()
                .flatten()
                .map(|manifest| manifest.plugins)
                .unwrap_or_default();
            return resolve_beside(&app, &paths);
        }
        if self.profile.is_none() {
            let list = self.builtin.join("plugins.toml");
            if let Ok(text) = fs::read_to_string(&list)
                && let Ok(parsed) = toml::from_str::<StarterPlugins>(&text)
            {
                return resolve_beside(&self.builtin, &parsed.plugins);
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
        let roots = packages::allow_replacing(roots, &theirs, &needed);
        self.with_shipped(packages::allow_replacing(roots, own, &picked))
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

fn resolve_beside(base: &Path, sources: &[String]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = sources
        .iter()
        .filter_map(|source| packages::beside(Some(base), source).ok().flatten())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}
