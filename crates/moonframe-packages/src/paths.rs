//! Where the app's folders are. The built-in app is read-only (inside a
//! macOS bundle it is signed, and each update replaces it); what the user
//! and their agents write goes in `~/.config/<name>`, laid over it.
//!
//! An app on the library (`moonframe::Moonframe`) has its own folder over
//! the toolbox, the starter's `app/`: from its bundle, from this checkout,
//! or compiled in (the moonframe crate's `embed` and `launch` find it).

mod editable;
mod plugin;
mod variant;

pub use variant::{Variant, set_variant, variant};

use {
    crate::packages,
    moonframe_core::{AppLayer, Replaces, Roots},
    moonframe_providers::Installed,
    std::{
        env,
        path::{Path, PathBuf},
    },
};

/// The app's name: its folders, and its document in herdr-core.
pub fn name() -> &'static str {
    &crate::identity().name
}

/// What keeps this run's things apart from every other app's and
/// profile's: its document in herdr-core, its tmux server, its terminals'
/// label. The app's name, with the profile's after it.
pub fn namespace(profile: Option<&str>) -> String {
    match profile {
        Some(profile) => format!("{}-{profile}", name()),
        None => name().to_owned(),
    }
}

/// The bundle's folder for the app's files: `Contents/Resources` inside a
/// macOS bundle, `share/<binary>` beside `bin/` in a Linux one (each bundled
/// app's binary has its own name), or the executable's own folder in the
/// Linux and Windows release archives. Only when it holds an `app` folder.
pub fn resources() -> Option<PathBuf> {
    let exe = env::current_exe().and_then(|exe| exe.canonicalize()).ok()?;
    let name = exe.file_name()?.to_str()?.to_owned();
    let dir = exe.parent()?;
    let root = dir.parent()?;
    [
        root.join("Resources"),
        root.join("share").join(name),
        dir.to_owned(),
    ]
    .into_iter()
    .find(|folder| folder.join("app").is_dir())
}

/// All that ships around `resources`: the `.app` it is in, else itself.
fn installation(resources: &Path) -> PathBuf {
    resources
        .ancestors()
        .nth(2)
        .filter(|folder| folder.extension().is_some_and(|found| found == "app"))
        .unwrap_or(resources)
        .to_owned()
}

/// The path from the user's folder that replaces `source`, a file of the
/// app under `resources`: the same path, whichever of the bundle's layers
/// it is in. None for a file that does not ship, or one with no such path.
fn overlay_of(source: &Path, resources: &Path) -> Option<PathBuf> {
    let source = source.canonicalize().ok()?;
    let resources = resources.canonicalize().ok()?;
    let shipped = source.strip_prefix(&resources).ok()?;
    if let Ok(path) = shipped
        .strip_prefix("app")
        .or_else(|_| shipped.strip_prefix("bundle/app"))
    {
        return Some(path.to_owned());
    }
    // A package's folder, then its path; a single-mod package has none.
    let path: PathBuf = shipped
        .strip_prefix("bundle/packages")
        .ok()?
        .components()
        .skip(1)
        .collect();
    (path.components().count() > 1).then_some(path)
}

/// Where in the user's folder a copy of the shipped file `source` goes, to
/// win over it.
pub fn overlay(source: &Path) -> Option<PathBuf> {
    overlay_of(source, &resources()?)
}

/// Whether the binary runs from a bundle.
pub fn in_bundle() -> bool {
    resources().is_some()
}

#[cfg(all(test, feature = "sealed"))]
#[allow(clippy::unwrap_used)]
mod sealed_tests {
    use super::*;

    #[test]
    fn bundle_layers_work_without_a_user_and_ignore_user_sources() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("toolbox");
        let app = dir.path().join("app");
        let package = dir.path().join("package");
        let user = dir.path().join("user");
        let own = user.join("profiles/test");
        for folder in [&base, &app, &package, &own] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("main.luau"), "return mod {}").unwrap();
        }
        std::fs::write(own.join("style.luau"), "error('must not load')").unwrap();
        let mut folders = Folders {
            builtin: base.clone(),
            host: None,
            user: None,
            profile: Some("test".into()),
            bundled: Some(Bundled {
                name: "test".into(),
                app: AppLayer {
                    path: app.clone(),
                    keep: Vec::new(),
                },
                packages: vec![package.clone()],
            }),
        };
        let roots = folders.roots();
        assert_eq!(roots.file("main.luau"), Some(app.join("main.luau")));
        assert_eq!(roots.layers().collect::<Vec<_>>(), [
            base.as_path(),
            package.as_path(),
            app.as_path()
        ]);
        folders.user = Some(user);
        assert_eq!(folders.roots(), roots);
        assert!(folders.settings().contains(&own.join("settings.toml")));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod overlay_tests {
    use super::*;

    #[test]
    fn a_shipped_file_keeps_its_path_in_the_users_folder() {
        let dir = tempfile::tempdir().unwrap();
        let resources = dir.path().join("A.app/Contents/Resources");
        let file = |path: &str| {
            let file = resources.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "").unwrap();
            file
        };
        let overlaid = |path: &str| overlay_of(&file(path), &resources);
        assert_eq!(
            overlaid("app/mods/status/main.luau"),
            Some("mods/status/main.luau".into())
        );
        assert_eq!(overlaid("bundle/app/main.luau"), Some("main.luau".into()));
        assert_eq!(
            overlaid("bundle/packages/kit/components/card.luau"),
            Some("components/card.luau".into())
        );
        // A single-mod package's main.luau is no shell.
        assert_eq!(overlaid("bundle/packages/kit/main.luau"), None);
        let outside = dir.path().join("mine.luau");
        std::fs::write(&outside, "").unwrap();
        assert_eq!(overlay_of(&outside, &resources), None);
        assert_eq!(
            installation(&resources.canonicalize().unwrap()).extension(),
            Some("app".as_ref())
        );
        assert_eq!(installation(dir.path()), dir.path());
    }

    /// Opened from its folder, hosted, or bundled, as in a profile.
    #[test]
    fn an_apps_mods_wait_to_be_mounted_however_it_is_opened() {
        let dir = tempfile::tempdir().unwrap();
        let folder = |name: &str| {
            let folder = dir.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            folder
        };
        let (toolbox, app, user) = (folder("toolbox"), folder("app"), folder("user"));
        let manifest = "[app]\nname = \"test\"\non_mount = [\"window-*\"]\n";
        std::fs::write(app.join("moonframe.toml"), manifest).unwrap();
        let layer = || AppLayer {
            path: app.clone(),
            keep: Vec::new(),
        };
        let opened = |builtin: &Path, host: Option<AppLayer>, bundled: Option<Bundled>| Folders {
            builtin: builtin.to_owned(),
            host,
            user: Some(user.clone()),
            profile: bundled.as_ref().map(|bundled| bundled.name.clone()),
            bundled,
        };
        let bundled = Bundled {
            name: "test".into(),
            app: layer(),
            packages: Vec::new(),
        };
        let hosted_profile = Folders {
            profile: Some("test".into()),
            ..opened(&toolbox, Some(layer()), None)
        };
        for folders in [
            opened(&app, None, None),
            opened(&toolbox, Some(layer()), None),
            opened(&toolbox, None, Some(bundled)),
            hosted_profile,
        ] {
            let roots = folders.own_roots();
            let waiting = roots.clone().loading_on_mount(["window-*".to_owned()]);
            assert_eq!(roots, waiting, "{folders:?}");
        }
    }
}

/// `$XDG_CACHE_HOME/<name>`, by default `~/.cache/<name>`.
pub fn cache() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache").unwrap_or_else(|| private().join("cache"))
}

/// Where the cache and state go when there is no home to put them in: a
/// folder of this run's own, made with a name no one can guess and only
/// this user's access. Never a fixed path in the shared temporary folder,
/// where another user could leave providers (code the app runs) or state
/// for the app to pick up.
fn private() -> PathBuf {
    static PRIVATE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    PRIVATE
        .get_or_init(|| {
            tempfile::Builder::new()
                .prefix(&format!("{}-", name()))
                .tempdir()
                .map(tempfile::TempDir::keep)
                .unwrap_or_else(|error| {
                    // Nowhere safe to write: the current folder, the user's own.
                    tracing::error!("cannot make a private folder: {error}");
                    PathBuf::from(".").join(format!(".{}", name()))
                })
        })
        .clone()
}

static USER_FOLDER: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();

/// Records the user's folder this run uses (`--user`, or the default; none
/// with `--no-user`), for what starts other runs of the app.
pub fn set_user_folder(folder: Option<PathBuf>) {
    let _ = USER_FOLDER.set(folder.map(|folder| std::path::absolute(&folder).unwrap_or(folder)));
}

/// The user's folder this run uses, once [`set_user_folder`] said.
pub fn user_folder() -> Option<PathBuf> {
    USER_FOLDER.get().cloned().flatten()
}

/// `$XDG_CONFIG_HOME/<name>`, by default `~/.config/<name>`: the user's
/// mods, providers, and stylesheet.
pub fn user() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", ".config")
}

/// Where wasm providers are built: `$XDG_CACHE_HOME/<name>/providers`,
/// by default under `~/.cache`.
pub fn builds() -> PathBuf {
    cache().join("providers")
}

/// Where providers save pictures for `ui.image` (avatars, previews):
/// `$XDG_CACHE_HOME/<name>/images`, by default under `~/.cache`. Views
/// may show files from here and from the app's own folders, nowhere else.
pub fn images() -> PathBuf {
    cache().join("images")
}

/// Where providers write files for mods to share (`app:share`), such as a
/// PDF: `$XDG_CACHE_HOME/<name>/share`, by default under `~/.cache`. Mods
/// may share files from here, the image cache and the app's own folders.
pub fn shared() -> PathBuf {
    cache().join("share")
}

/// Where the inspector saves the selected element for agents:
/// `$XDG_CACHE_HOME/<name>/selection.md`, by default under `~/.cache`.
pub fn selection() -> PathBuf {
    cache().join("selection.md")
}

/// Where state outlives the app (each mod's state, and topics):
/// `$XDG_STATE_HOME/<name>/state.sqlite`, by default under
/// `~/.local/state`; outside the user's folder, which the window watches.
/// Each profile keeps its own, `state-<profile>.sqlite`.
pub fn state(profile: Option<&str>) -> PathBuf {
    let file = match profile {
        Some(name) => format!("state-{name}.sqlite"),
        None => "state.sqlite".to_owned(),
    };
    state_dir().join(file)
}

/// Where a profile's providers keep their `storage`, and `secrets` where the
/// system has no keyring for them.
pub fn provider_data(profile: Option<&str>) -> PathBuf {
    state(profile).with_file_name("provider-data")
}

/// The per-app state directory (`$XDG_STATE_HOME/<name>`).
pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").unwrap_or_else(|| private().join("state"))
}

/// Where Tailor keeps an app profile's local interaction log:
/// `$XDG_STATE_HOME/<name>/activity.sqlite` (or `activity-<profile>.sqlite`).
pub fn activity(profile: Option<&str>) -> PathBuf {
    let file = match profile {
        Some(name) => format!("activity-{name}.sqlite"),
        None => "activity.sqlite".to_owned(),
    };
    state_dir().join(file)
}

/// Where Tailor keeps an app profile's distilled memory files (`memory/<profile>/`).
pub fn memory_dir(profile: Option<&str>) -> PathBuf {
    let folder = profile.unwrap_or("default");
    state_dir().join("memory").join(folder)
}

/// Where Tailor keeps cross-app user-level memory files (`memory-user/`).
pub fn user_memory_dir() -> PathBuf {
    state_dir().join("memory-user")
}

/// Where profiles live in the user's folder: `profiles/<name>`.
const PROFILES: &str = "profiles";

/// An app bundled whole (`just bundle-app NAME`): `Contents/Resources/bundle`
/// holds the app package in `app/` and what it requires in `packages/`, as
/// they ship, so it runs without anything installed.
#[derive(Clone, Debug)]
pub struct Bundled {
    /// The app's name, which names its profile in the user's folder.
    pub name: String,
    app: AppLayer,
    packages: Vec<PathBuf>,
}

/// The app bundled beside the binary, if any.
pub fn bundled() -> Option<Bundled> {
    let bundle = resources()?.join("bundle");
    let app = bundle.join("app");
    let manifest = packages::App::read(&app)
        .inspect_err(|problem| tracing::warn!("the bundled app: {problem}"))
        .ok()??;
    let mut packages: Vec<PathBuf> = std::fs::read_dir(bundle.join("packages"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    packages.sort();
    Some(Bundled {
        name: manifest.name,
        app: AppLayer {
            path: app,
            keep: manifest.keep,
        },
        packages,
    })
}

/// The folders one window runs on.
#[derive(Clone, Debug)]
pub struct Folders {
    /// The built-in app: the starter's, or the toolbox under a host's.
    pub builtin: PathBuf,
    /// An app on the library's own folder, over the toolbox.
    pub host: Option<AppLayer>,
    /// The user's folder, unless `--no-user`.
    pub user: Option<PathBuf>,
    /// The profile, if any: another app, kept in `profiles/<name>` in the
    /// user's folder.
    pub profile: Option<String>,
    /// The app bundled with the binary, which the profile runs.
    pub bundled: Option<Bundled>,
}

impl Folders {
    /// Where this window's own files go: its mods, packages, and
    /// settings. A profile's folder, else the user's.
    pub fn own(&self) -> Option<PathBuf> {
        let user = self.user.as_ref()?;
        Some(match &self.profile {
            Some(name) => profile(user, name),
            None => user.clone(),
        })
    }

    /// The folders of the app that are not in [`Folders::own`]: the built-in
    /// one, which may be a folder of the user's (`moonframe DIR`), a host's,
    /// or those bundled with the binary. Packages go over them, so the mods
    /// their providers trust are the app's to name when one is installed.
    pub fn shipped(&self) -> Vec<PathBuf> {
        let host = self.host.iter().map(|host| host.path.clone());
        let bundled = self.bundled.iter().flat_map(|bundled| {
            let packages = bundled.packages.iter().cloned();
            packages.chain([bundled.app.path.clone()])
        });
        [self.builtin.clone()]
            .into_iter()
            .chain(host)
            .chain(bundled)
            // On or off, as one is turned on without being asked about.
            .chain(self.plugins_on())
            .collect()
    }

    /// [`Folders::shipped`], or `None` for a profile whose app is not known:
    /// it has none installed, and this binary brings none, as when the
    /// starter's command is given the profile of an app bundled elsewhere.
    pub fn known_shipped(&self) -> Option<Vec<PathBuf>> {
        let unknown = self.profile.is_some() && self.app().is_none();
        (!unknown).then(|| self.shipped())
    }

    /// The app as installed, when it runs from its bundle's own files: an
    /// installed binary can be pointed at a folder of the user's instead.
    pub fn installed(&self) -> Option<Installed> {
        let resources = resources()?.canonicalize().ok()?;
        let builtin = self.builtin.canonicalize().ok()?;
        if !builtin.starts_with(&resources) {
            return None;
        }
        let binary = env::current_exe().and_then(|exe| exe.canonicalize()).ok()?;
        let mut check = format!("\"{}\"", binary.display());
        if let Some(user) = &self.user {
            check.push_str(&format!(" --user \"{}\"", user.display()));
        }
        if let Some(profile) = &self.profile {
            check.push_str(&format!(" --profile {profile}"));
        }
        check.push_str(" --check");
        let skill = builtin.join("providers/skills/skills/moonframe/SKILL.md");
        Some(Installed {
            bundle: installation(&resources),
            files: self
                .bundled
                .as_ref()
                .map_or_else(|| builtin.clone(), |bundled| bundled.app.path.clone()),
            folder: self.own().or_else(user)?,
            check,
            skill: skill.is_file().then_some(skill),
        })
    }

    /// The layers: the built-in app, under the packages the user enabled
    /// and the user's folder. In a profile, under the profile's packages,
    /// its app, the user's stylesheet, and the profile's folder.
    pub fn roots(&self) -> Roots {
        self.with_variant(self.own_roots())
    }

    /// [`Folders::roots`] before a variant run changes them.
    fn own_roots(&self) -> Roots {
        let (roots, running) = self.layered_roots();
        let manifest = packages::App::read(&running).ok().flatten();
        packages::permissions::guarded(roots)
            .loading_on_mount(manifest.map(|app| app.on_mount).unwrap_or_default())
    }

    /// The layers, and the folder of the app they run.
    fn layered_roots(&self) -> (Roots, PathBuf) {
        if cfg!(feature = "sealed")
            && let Some(bundled) = &self.bundled
        {
            let roots = Roots::bundled(
                self.builtin.clone(),
                bundled.packages.clone(),
                bundled.app.clone(),
            );
            return (roots, bundled.app.path.clone());
        }
        match (&self.user, &self.profile) {
            (Some(user), Some(name)) => {
                let own = profile(user, name);
                let (mut packages, mut app) = packages::enabled_layers(&own, true);
                let shipped: &[PathBuf] = (self.bundled.as_ref()).map_or(&[], |b| &b.packages);
                // A bundle brings its app and what it requires; the user's
                // own packages in its profile go over them.
                if let Some(bundled) = &self.bundled {
                    packages.splice(0..0, bundled.packages.iter().cloned());
                    app = Some(bundled.app.clone());
                }
                // A profile with no app of its own runs the host's.
                let app = app.or_else(|| self.host.clone());
                let running = app.as_ref().map(|app| app.path.clone());
                // What it ships turned on is part of the app: over the user's
                // packages, so that none takes the place of a mod of it, and
                // with that what the app's providers let it do.
                let on = packages::plugins::layers(Some(&own), self.plugins_on());
                packages.extend(on.iter().cloned());
                let roots = Roots::profile(
                    self.builtin.clone(),
                    packages.clone(),
                    app,
                    Some(user.clone()),
                    own.clone(),
                );
                // What a bundle brings is part of its app.
                let roots =
                    (shipped.iter().chain(&on)).fold(roots, |roots, folder| roots.trusting(folder));
                let roots = packages::permissions::granted(roots, &own, running.as_deref());
                let roots = packages::unasked::apply(roots, &own, &on);
                let roots = self.with_shipped(packages::allow_replacing(
                    roots,
                    &own,
                    &packages,
                    &self.shipped(),
                ));
                (roots, running.unwrap_or_else(|| self.builtin.clone()))
            },
            (user, _) => {
                let mut packages = user
                    .as_deref()
                    .map(|user| packages::enabled_layers(user, false).0)
                    .unwrap_or_default();
                let on = packages::plugins::layers(user.as_deref(), self.plugins_on());
                packages.extend(on.iter().cloned());
                let (builtin, over) = (self.builtin.clone(), packages.clone());
                let roots = match &self.host {
                    Some(host) => Roots::hosted(builtin, host.clone(), over, user.clone()),
                    None => Roots::with_packages(builtin, over, user.clone()),
                };
                let roots = (on.iter()).fold(roots, |roots, folder| roots.trusting(folder));
                let roots = match user {
                    Some(user) => {
                        let roots = packages::permissions::granted(roots, user, None);
                        let roots = packages::unasked::apply(roots, user, &on);
                        packages::allow_replacing(roots, user, &packages, &self.shipped())
                    },
                    None => roots,
                };
                let running = self.host.as_ref().map(|host| &host.path);
                (roots, running.unwrap_or(&self.builtin).clone())
            },
        }
    }

    /// `roots` with the bundle's own packages replacing what they like of the
    /// app's components: they ship as part of it.
    fn with_shipped(&self, roots: Roots) -> Roots {
        let packages = self.bundled.iter().flat_map(|bundled| &bundled.packages);
        packages.fold(roots, |roots, folder| {
            roots.replacing(folder, &Replaces::Any)
        })
    }

    /// The `settings.toml` files, highest first: the profile's, then the
    /// user's, so a profile starts in the theme the user picked.
    pub fn settings(&self) -> Vec<PathBuf> {
        self.own()
            .into_iter()
            .chain(self.profile.as_ref().and(self.user.clone()))
            .map(|folder| folder.join("settings.toml"))
            .collect()
    }

    /// The flags this app accepts through `config` and reads as `app.config`.
    pub fn config_keys(&self) -> Vec<String> {
        self.manifest().map(|app| app.config).unwrap_or_default()
    }

    /// The profile's app package, as the layers have it.
    fn app(&self) -> Option<PathBuf> {
        if let Some(bundled) = &self.bundled {
            return Some(bundled.app.path.clone());
        }
        let own = self.own().filter(|_| self.profile.is_some());
        own.and_then(|own| packages::enabled_layers(&own, true).1)
            .or_else(|| self.host.clone())
            .map(|app| app.path)
    }

    /// The profile's app package's `[app]`, if it has one.
    pub(crate) fn manifest(&self) -> Option<packages::App> {
        self.app()
            .and_then(|app| packages::App::read(&app).ok().flatten())
    }

    /// Whether this window runs an app installed from a bundle or remote
    /// package (rather than a locally linked or source folder). Used by Tailor
    /// to ask before logging installed cask/package apps (section 1.3).
    pub fn installed_from_cask(&self) -> bool {
        if self.bundled.is_some() {
            return true;
        }
        self.own()
            .is_some_and(|own| packages::has_installed_app(&own))
    }

    /// Where Check for Updates looks, if anywhere: in a profile, its app's
    /// `updates` and `version`, or Moonframe's `apps-v<version>` and
    /// `<name>-v<version>` releases for shipped apps (`[release]`); else the app's own (the starter's
    /// is Moonframe's repository). Only an install running the app being
    /// updated is replaced: the starter's `.app` with a profile in it is
    /// not the profile's app.
    pub fn updates(&self) -> Option<crate::update::Source> {
        let (repo, version, tag_prefixes, asset_prefix) = match &self.profile {
            Some(_) => {
                let manifest = self.manifest()?;
                if let Some(repo) = manifest.updates {
                    (repo, manifest.version?, Vec::new(), None)
                } else if manifest.shipped {
                    let own = format!("{}-v", manifest.name);
                    let title = manifest.title.unwrap_or(manifest.name);
                    let version = manifest
                        .version
                        .unwrap_or_else(|| crate::identity().version.clone());
                    (
                        "moonframehq/moonframe".to_owned(),
                        version,
                        vec!["apps-v".to_owned(), own],
                        Some(format!("{}-", title.replace(' ', "-"))),
                    )
                } else {
                    return None;
                }
            },
            None => (
                crate::identity().updates.clone()?,
                crate::identity().version.clone(),
                crate::identity().update_tags.clone().into_iter().collect(),
                None,
            ),
        };
        let replaceable = self.profile.is_none() || self.bundled.is_some();
        Some(crate::update::Source {
            repo,
            version,
            tag_prefixes,
            asset_prefix,
            target: crate::update::running_target().filter(|_| replaceable),
        })
    }

    /// Whether the app runs once, as its manifest's `single_instance` says.
    pub fn single_instance(&self) -> bool {
        self.manifest().is_some_and(|app| app.single_instance)
    }

    /// The URL schemes the app opens: its manifest's `schemes`, and outside
    /// a profile also those the app was launched with.
    pub fn schemes(&self) -> Vec<String> {
        let mut schemes = self.manifest().map(|app| app.schemes).unwrap_or_default();
        if self.profile.is_none() {
            schemes.extend(crate::identity().schemes.iter().cloned());
        }
        schemes.sort();
        schemes.dedup();
        schemes
    }

    /// The app's name for people: its manifest's title, else its name, else
    /// the profile's, else the one the app was launched with.
    pub fn title(&self) -> String {
        let manifest = self
            .app()
            .and_then(|app| packages::App::read(&app).ok().flatten());
        manifest
            .and_then(|app| app.title.or(Some(app.name)))
            .or_else(|| self.profile.clone())
            .unwrap_or_else(|| crate::identity().title.clone())
    }

    /// The name plugins know the app by: its manifest's, else the
    /// profile's, else the one it was launched with (`moonframe`, the
    /// starter).
    pub fn app_name(&self) -> String {
        self.manifest()
            .map(|app| app.name)
            .or_else(|| self.profile.clone())
            .unwrap_or_else(|| crate::identity().name.clone())
    }

    /// The app's own icon, for the Dock, if it has one: the one its
    /// manifest names, else its `icon.png`.
    pub fn icon(&self) -> Option<PathBuf> {
        let app = self.app()?;
        let named = packages::App::read(&app)
            .ok()
            .flatten()
            .and_then(|app| app.icon);
        Some(app.join(named.as_deref().unwrap_or("icon.png"))).filter(|icon| icon.is_file())
    }

    /// The app id for the window system: each profile is an app of its own.
    pub fn app_id(&self) -> String {
        let id = &crate::identity().id;
        match &self.profile {
            Some(name) => format!("{id}.{name}"),
            None => id.clone(),
        }
    }
}

/// The folder of every profile in the user's folder `user`.
pub fn profiles_folder(user: &Path) -> PathBuf {
    user.join(PROFILES)
}

/// The folder of the profile `name` in the user's folder `user`.
pub fn profile(user: &Path, name: &str) -> PathBuf {
    profiles_folder(user).join(name)
}

/// The profiles in the user's folder `user`, by name.
pub fn profiles(user: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(profiles_folder(user))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| packages::valid_name(name))
        .collect();
    names.sort();
    names
}

fn xdg(variable: &str, fallback: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .map(PathBuf::from)
        // The spec ignores relative values.
        .filter(|dir| dir.is_absolute())
        .or_else(|| moonframe_providers::program::home().map(|home| home.join(fallback)))
        .map(|dir| dir.join(name()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod cask_tests {
    use super::*;

    #[test]
    fn installed_from_cask_uses_manifest_link_flag_and_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let profile_dir = dir.path().join("profiles/notes");
        let pkg_dir = profile_dir.join("packages/github.com/org/notes");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::write(pkg_dir.join("moonframe.toml"), "[app]\nname = \"notes\"\n").unwrap();

        // Cloned/installed app with SSH URL (no http/https) still counts as installed.
        std::fs::write(
            profile_dir.join("packages.toml"),
            "[package.\"github.com/org/notes\"]\nurl = \"git@github.com:org/notes.git\"\n",
        )
        .unwrap();
        assert!(packages::has_installed_app(&profile_dir));

        // Linked local app folder is the user's own source -> false.
        let pkg_url = toml::Value::String(pkg_dir.to_string_lossy().into_owned());
        std::fs::write(
            profile_dir.join("packages.toml"),
            format!("[package.\"local/notes\"]\nurl = {pkg_url}\nlink = true\n"),
        )
        .unwrap();
        assert!(!packages::has_installed_app(&profile_dir));

        // Malformed packages.toml fails closed -> true.
        std::fs::write(profile_dir.join("packages.toml"), "not valid = [toml").unwrap();
        assert!(packages::has_installed_app(&profile_dir));
    }
}
