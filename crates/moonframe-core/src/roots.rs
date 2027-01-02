//! Where an app's files come from: folders laid over each other, lowest
//! first. The app ships one (its built-in mods, providers, and stylesheet),
//! the packages the user installed go over it, and the user's
//! `~/.config/moonframe` goes on top, so an update to the app or a
//! package never touches what the user wrote, and the user can replace any
//! part of either by giving it the same name.
//!
//! - `main.luau`: the highest app layer's; packages never replace the shell.
//! - `style.luau`: every layer's, merged (see `Workspace`).
//! - `mods/<name>/`, `providers/<name>/`, `components/<name>.luau`: by name,
//!   the highest layer's replaces the others whole.
//!
//! A package is either laid out like an app folder, or is a single mod: a
//! folder with `main.luau` at its root, named after the folder.
//!
//! A profile ([`Roots::profile`]) is another app run from the same binary,
//! often one installed whole: an app package brings its own shell and mods,
//! and the built-in app under it is only a toolbox of providers,
//! components, and styles, with none of its mods unless the app keeps them.

use {
    crate::{disk, host_permissions::Granted},
    std::{
        collections::{BTreeMap, BTreeSet},
        fmt,
        path::{Path, PathBuf},
    },
};

mod hosts;
mod packaged;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roots {
    layers: Vec<Layer>,
    entries: BTreeMap<String, crate::entries::Entry>,
    sent_states: BTreeMap<String, crate::workspace::SentState>,
    pub(crate) on_mount: BTreeSet<String>,
    /// The mods of the app's own that load as they are first used, by name
    /// (`window-*`); see [`Roots::loading_on_mount`].
    lazy: Vec<String>,
    host: hosts::Declared,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Layer {
    path: PathBuf,
    role: Role,
    /// What the user allows a package they installed; none for a layer of
    /// the app's own, such as a package it requires.
    plugin: Option<Grants>,
    /// The user lets agents use a package's tools without asking them.
    unasked: bool,
    /// For a package.
    replaces: Replaces,
    /// The mods an installed package may not bring ([`Roots::withholding`]).
    withheld: BTreeSet<String>,
    /// The user's own folder, or a profile's: where they and agents write.
    user: bool,
}

/// What an installed package may do beyond drawing, by its mods and the
/// components they draw. Nothing, unless the user said so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grants {
    /// Reads the conversations in `app.chat`, not only the list of chats.
    pub read_chats: bool,
    /// Puts text in the message box, with `app:suggest`.
    pub suggest: bool,
    /// Gives the agents of the user's chats tools (`agents.tools`).
    pub tools: bool,
    /// Tells the agent of each new chat something, with `app:brief`.
    pub brief: bool,
    /// Starts a chat with its own words on the user's click, with
    /// `app:start-chat`.
    pub start_chats: bool,
    /// Keeps a chat from being deleted for its age, with `app:keep-chat`.
    pub keep_chats: bool,
    /// Wakes a chat with a message that is not the user's, with
    /// `app:poke-chat`.
    pub poke_chats: bool,
    /// Has the app send it messages at set times, with `provider:jobs`.
    pub jobs: bool,
    /// Works the pages of its own `ui.browser`s, with `app:page`.
    pub pages: bool,
    /// Draws the way back and forward (the region `header-start`): it reads
    /// where the user has been, and takes them there with `app:go`.
    pub trail: bool,
    /// Which of the app's own permissions it has.
    pub host: Granted,
}

impl Grants {
    /// Whether all that `other` allows is allowed here too.
    fn covers(self, other: Self) -> bool {
        let Self {
            read_chats,
            suggest,
            tools,
            brief,
            start_chats,
            keep_chats,
            poke_chats,
            jobs,
            pages,
            trail,
            host,
        } = other;
        self.read_chats >= read_chats
            && self.suggest >= suggest
            && self.tools >= tools
            && self.brief >= brief
            && self.start_chats >= start_chats
            && self.keep_chats >= keep_chats
            && self.poke_chats >= poke_chats
            && self.jobs >= jobs
            && self.trail >= trail
            && self.pages >= pages
            && self.host.covers(host)
    }
}

/// The installed package a module came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plugin<'a> {
    pub(crate) folder: &'a Path,
    /// Its folder's name, as the Plugins window shows it.
    pub(crate) name: &'a str,
    pub(crate) grants: Grants,
}

impl Layer {
    fn as_plugin(&self) -> Option<Plugin<'_>> {
        Some(Plugin {
            folder: &self.path,
            name: self.path.file_name()?.to_str()?,
            grants: self.plugin?,
        })
    }
}

/// Which of the app's components a package brings its own in place of. A
/// component runs as the mod that draws it, so whoever writes one has the
/// rights of that mod, the shell included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replaces {
    /// The ones the user agreed to.
    These(BTreeSet<String>),
    /// Any: it ships with the app, as part of it.
    Any,
}

/// What a layer may bring.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Role {
    /// Everything, the shell included: the built-in app, the user's
    /// folder, or a profile's app package.
    App,
    /// Everything but the shell: a package someone published.
    Package,
    /// The built-in app under another app: its providers, components, and
    /// stylesheet, and of its mods only these.
    Toolbox(Vec<String>),
    /// Only its stylesheet: the user's own folder under a profile, so what
    /// they style everywhere follows them into every app.
    Style,
}

/// An app package for [`Roots::profile`]: its folder, and the built-in mods
/// it keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppLayer {
    pub path: PathBuf,
    pub keep: Vec<String>,
}

impl Layer {
    /// Made absolute: providers run in folders of their own, where a
    /// relative path would mean something else.
    fn new(path: PathBuf, role: Role) -> Self {
        Self {
            path: std::path::absolute(&path).unwrap_or(path),
            plugin: (role == Role::Package).then(Grants::default),
            role,
            unasked: false,
            replaces: Replaces::These(BTreeSet::new()),
            withheld: BTreeSet::new(),
            user: false,
        }
    }

    /// The user's own folder: an app folder, but not one that shipped.
    fn user(path: PathBuf) -> Self {
        Self {
            user: true,
            ..Self::new(path, Role::App)
        }
    }

    /// A package that ships in the app's own bundle.
    fn shipped(path: PathBuf) -> Self {
        Self {
            replaces: Replaces::Any,
            ..Self::new(path, Role::Package)
        }
    }

    /// Whether its component `name` counts, where the app has the names in
    /// `own`.
    fn brings_component(&self, name: &str, own: &BTreeSet<String>) -> bool {
        self.role != Role::Package
            || !own.contains(name)
            || match &self.replaces {
                Replaces::Any => true,
                Replaces::These(names) => names.contains(name),
            }
    }

    /// A package that is one mod rather than an app folder.
    fn single_mod(&self) -> bool {
        self.role == Role::Package && disk::is_file(&self.path.join("main.luau"))
    }

    /// Whether it brings anything under `dir`: `mods`, `providers`,
    /// `components`, and so on.
    fn brings(&self, dir: &str) -> bool {
        self.role != Role::Style || dir.is_empty()
    }

    /// Whether it brings the mod `name`.
    fn brings_mod(&self, name: &str) -> bool {
        match &self.role {
            Role::App => true,
            // An agent writes a chat's window in the user's folder, and the
            // user's yes to that chat goes by its name: a package can't take
            // it. Nor a `settings-` name: providers trust an app's Settings
            // pages by name, and a package installed before the app had one
            // was never asked about it.
            Role::Package => {
                !crate::chat_window(name)
                    && !name.starts_with("settings-")
                    && !(self.plugin.is_some() && self.withheld.contains(name))
            },
            // Every app gets the Developer tools: they show only in
            // Developer Mode, and are how its Luau is changed as it runs.
            // Keeping the sparkle keeps the window it opens.
            Role::Toolbox(keep) => {
                name == crate::DEVTOOLS
                    || name == crate::DEVTOOLS_ACTIVITY
                    || keep.iter().any(|kept| {
                        kept == name || (kept == crate::FEEDBACK && name == crate::FEEDBACK_WINDOW)
                    })
            },
            Role::Style => false,
        }
    }
}

impl Roots {
    fn from_layers(layers: Vec<Layer>) -> Self {
        Self {
            layers,
            entries: BTreeMap::new(),
            sent_states: BTreeMap::new(),
            on_mount: BTreeSet::new(),
            lazy: Vec::new(),
            host: hosts::Declared::default(),
        }
    }

    /// A sealed profile: only the toolbox, required packages and app it ships.
    /// Settings and saved state can still live outside these source layers.
    pub fn bundled(toolbox: PathBuf, packages: Vec<PathBuf>, app: AppLayer) -> Self {
        let layers = [Layer::new(toolbox, Role::Toolbox(app.keep))]
            .into_iter()
            .chain(packages.into_iter().map(Layer::shipped))
            .chain([Layer::new(app.path, Role::App)])
            // All of it was sealed in with the app.
            .map(|layer| Layer {
                plugin: None,
                ..layer
            })
            .collect();
        Self::from_layers(layers)
    }

    /// App folders, `layers` lowest first.
    pub fn new(layers: impl IntoIterator<Item = PathBuf>) -> Self {
        Self::from_layers(
            layers
                .into_iter()
                .map(|path| Layer::new(path, Role::App))
                .collect(),
        )
    }

    /// `builtin`, each package over it in order, and `user` on top.
    pub fn with_packages(
        builtin: PathBuf,
        packages: impl IntoIterator<Item = PathBuf>,
        user: Option<PathBuf>,
    ) -> Self {
        let layers = [Layer::new(builtin, Role::App)]
            .into_iter()
            .chain(
                packages
                    .into_iter()
                    .map(|path| Layer::new(path, Role::Package)),
            )
            .chain(user.map(Layer::user))
            .collect();
        Self::from_layers(layers)
    }

    /// A profile: `builtin`, the profile's `packages`, its `app` package
    /// over them, the stylesheet of the user's `global` folder, and the
    /// profile's own folder on top. With an app package, the built-in app
    /// brings only the mods the app keeps, and never its shell; without
    /// one, the profile starts as the built-in app does.
    pub fn profile(
        builtin: PathBuf,
        packages: impl IntoIterator<Item = PathBuf>,
        app: Option<AppLayer>,
        global: Option<PathBuf>,
        profile: PathBuf,
    ) -> Self {
        let base = match &app {
            Some(app) => Role::Toolbox(app.keep.clone()),
            None => Role::App,
        };
        let layers = [Layer::new(builtin, base)]
            .into_iter()
            .chain(
                packages
                    .into_iter()
                    .map(|path| Layer::new(path, Role::Package)),
            )
            .chain(app.map(|app| Layer::new(app.path, Role::App)))
            .chain(global.map(|path| Layer::new(path, Role::Style)))
            .chain([Layer::user(profile)])
            .collect();
        Self::from_layers(layers)
    }

    /// An app built on the library: `toolbox` (the built-in app, which
    /// brings only the mods `app` keeps, and never its shell), the host's
    /// own `app` over it, the `packages` the user installed over that, and
    /// the user's folder on top: the host takes the place the built-in app
    /// has in [`Roots::with_packages`].
    pub fn hosted(
        toolbox: PathBuf,
        app: AppLayer,
        packages: impl IntoIterator<Item = PathBuf>,
        user: Option<PathBuf>,
    ) -> Self {
        let layers = [
            Layer::new(toolbox, Role::Toolbox(app.keep)),
            Layer::new(app.path, Role::App),
        ]
        .into_iter()
        .chain(
            packages
                .into_iter()
                .map(|path| Layer::new(path, Role::Package)),
        )
        .chain(user.map(Layer::user))
        .collect();
        Self::from_layers(layers)
    }

    /// These roots with what the user allows the package laid from `folder`;
    /// one never named here may do nothing that is asked about.
    #[must_use]
    pub fn granting(self, folder: &Path, grants: Grants) -> Self {
        self.with_plugin(folder, Some(grants))
    }

    /// These roots with the package laid from `folder` as a part of the app:
    /// one it requires, or ships.
    #[must_use]
    pub fn trusting(self, folder: &Path) -> Self {
        self.with_plugin(folder, None)
    }

    /// These roots with agents using the tools of the package laid from
    /// `folder` without asking, as the user said.
    #[must_use]
    pub fn unasking(mut self, folder: &Path) -> Self {
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
        for layer in &mut self.layers {
            layer.unasked |= layer.role == Role::Package && layer.path == folder;
        }
        self
    }

    /// Whether `source` is in a package [`Roots::unasking`] named.
    pub fn is_unasked(&self, source: &Path) -> bool {
        self.layer_of(source).is_some_and(|layer| layer.unasked)
    }

    fn with_plugin(mut self, folder: &Path, plugin: Option<Grants>) -> Self {
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
        for layer in &mut self.layers {
            if layer.role == Role::Package && layer.path == folder {
                layer.plugin = plugin;
            }
        }
        self
    }

    /// These roots with the package at `folder` bringing its own of the app's
    /// components `replaces` says. Without this it brings none: the app's
    /// are used.
    #[must_use]
    pub fn replacing(mut self, folder: &Path, replaces: &Replaces) -> Self {
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
        for layer in &mut self.layers {
            if layer.role == Role::Package && layer.path == folder {
                layer.replaces.clone_from(replaces);
            }
        }
        self
    }

    /// These roots with the package at `folder` bringing none of the `mods`:
    /// the app trusts what goes by their names, and the user was not asked. One
    /// that is a part of the app ([`Roots::trusting`]) brings them still.
    #[must_use]
    pub fn withholding(mut self, folder: &Path, mods: &BTreeSet<String>) -> Self {
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
        for layer in &mut self.layers {
            if layer.role == Role::Package && layer.path == folder {
                layer.withheld.clone_from(mods);
            }
        }
        self
    }

    /// These roots with `top` laid over every layer as an app folder: its
    /// mods, components and providers replace theirs by name, its
    /// `main.luau` replaces the shell and its `style.luau` merges over
    /// theirs. What a variant run (`moonframe variants`) shows.
    #[must_use]
    pub fn over(mut self, top: PathBuf) -> Self {
        self.layers.push(Layer::new(top, Role::App));
        self
    }

    /// These roots with the layer at `from` read from `to` instead: to load
    /// a copy of a folder as it was, without touching the folder.
    pub fn moved(&self, from: &Path, to: &Path) -> Self {
        let resolved = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let from = resolved(from);
        let mut moved = self.clone();
        for layer in &mut moved.layers {
            if resolved(&layer.path) == from {
                to.clone_into(&mut layer.path);
            }
        }
        moved
    }

    /// The layers that bring an app of their own, the ones a change to the
    /// app lands in: never a package, which has its own updates.
    pub fn app_layers(&self) -> impl Iterator<Item = &Path> {
        self.layers
            .iter()
            .filter(|layer| matches!(layer.role, Role::App | Role::Toolbox(_)))
            .map(|layer| layer.path.as_path())
    }

    /// Whether `source` belongs to one of [`Roots::app_layers`]: the
    /// deepest layer holding it decides, so a package installed inside the
    /// user's folder (`packages/<name>`) is still a package.
    pub fn in_app_layer(&self, source: &Path) -> bool {
        self.layer_of(source)
            .is_some_and(|layer| matches!(layer.role, Role::App | Role::Toolbox(_)))
    }

    /// Whether `source` shipped with an app: in one of
    /// [`Roots::app_layers`], and not the user's folder, where agents write
    /// too.
    pub fn is_shipped(&self, source: &Path) -> bool {
        self.in_app_layer(source) && self.layer_of(source).is_some_and(|layer| !layer.user)
    }

    /// Whether `source` is the app's: shipped with it, or in a package it
    /// requires or turns on. Neither the user's folder nor a plugin of theirs.
    pub(crate) fn is_the_apps(&self, source: &Path) -> bool {
        self.layer_of(source)
            .is_some_and(|layer| !layer.user && layer.plugin.is_none())
    }

    /// The folder of the package `source` is in, if it is in one.
    pub(crate) fn package_of(&self, source: &Path) -> Option<&Path> {
        self.layer_of(source)
            .filter(|layer| layer.role == Role::Package)
            .map(|layer| layer.path.as_path())
    }

    /// Whether `a` and `b` came together: in one package, or one app folder.
    pub(crate) fn together(&self, a: &Path, b: &Path) -> bool {
        let folder = |source| self.layer_of(source).map(|layer| layer.path.as_path());
        folder(a).is_some_and(|a| folder(b) == Some(a))
    }

    /// The deepest layer holding `source`.
    fn layer_of(&self, source: &Path) -> Option<&Layer> {
        self.layers
            .iter()
            .filter(|layer| source.starts_with(&layer.path))
            .max_by_key(|layer| layer.path.components().count())
    }

    /// Whether what is at `source` may read the conversations in
    /// `app.chat`: the app's own may, a package only as the user allows,
    /// and what no layer holds (a folder a host or a scratch window added)
    /// never.
    pub(crate) fn reads_chats(&self, source: &Path) -> bool {
        self.layer_of(source)
            .is_some_and(|layer| layer.plugin.is_none_or(|grants| grants.read_chats))
    }

    /// Whether what is at `source` may show where the user has been: the
    /// app's own and the user's may, a package only as the user allows.
    pub(crate) fn shows_trail(&self, source: &Path) -> bool {
        self.layer_of(source)
            .is_some_and(|layer| layer.plugin.is_none_or(|grants| grants.trail))
    }

    /// Whether what is at `source` may read what a provider keeps private:
    /// the app's own and the user's may, an installed package never, nor what
    /// no layer holds.
    pub(crate) fn reads_private(&self, source: &Path) -> bool {
        self.layer_of(source)
            .is_some_and(|layer| layer.plugin.is_none())
    }

    /// The installed package `source` is in, if it is in one.
    pub(crate) fn plugin(&self, source: &Path) -> Option<Plugin<'_>> {
        self.layer_of(source)?.as_plugin()
    }

    /// Every installed package.
    pub(crate) fn plugins(&self) -> impl Iterator<Item = Plugin<'_>> {
        self.layers.iter().filter_map(Layer::as_plugin)
    }

    /// Whether the app has the `chat` provider: then packages may do with
    /// chats only what the user allows.
    pub(crate) fn has_chats(&self) -> bool {
        self.has_provider("chat")
    }

    /// Whether the app itself brings the provider `name`.
    pub(crate) fn has_provider(&self, name: &str) -> bool {
        let manifest = format!("providers/{name}/provider.toml");
        self.layers
            .iter()
            .filter(|layer| layer.plugin.is_none() && layer.brings("providers"))
            .any(|layer| disk::is_file(&layer.path.join(&manifest)))
    }

    /// The installed package `source` is in, if it is in one: its grants say
    /// whether it may have jobs. One that is a part of the app has none.
    pub(crate) fn job_plugin(&self, source: &Path) -> Option<Plugin<'_>> {
        self.layer_of(source)?.as_plugin()
    }

    /// The plugin `source` is in, by [`Self::package_id`]: none for the app's
    /// or the user's own.
    pub(crate) fn plugin_of(&self, source: &Path) -> Option<String> {
        let plugin = self.layer_of(source)?.as_plugin()?;
        Some(self.package_id(plugin.folder))
    }

    /// The packages that may have jobs now, by [`Self::package_id`].
    pub(crate) fn job_plugins(&self) -> impl Iterator<Item = String> {
        let plugins = self.layers.iter().filter_map(Layer::as_plugin);
        plugins
            .filter(|plugin| plugin.grants.jobs)
            .map(|plugin| self.package_id(plugin.folder))
    }

    /// What tells the package at `folder` from every other: where it is in the
    /// user's folder (`packages/github.com/<owner>/<repo>`), else the whole
    /// path. Two plugins may have one name.
    pub(crate) fn package_id(&self, folder: &Path) -> String {
        let own = self.layers.iter().filter(|layer| layer.user);
        let inside = own.filter_map(|layer| folder.strip_prefix(&layer.path).ok());
        let Some(short) = inside.min_by_key(|path| path.components().count()) else {
            return folder.to_string_lossy().into_owned();
        };
        // Written the same on every system.
        let parts: Vec<_> = short.iter().map(|part| part.to_string_lossy()).collect();
        parts.join("/")
    }

    /// Every folder, lowest first.
    pub fn layers(&self) -> impl Iterator<Item = &Path> {
        self.layers.iter().map(|layer| layer.path.as_path())
    }

    /// The highest app layer's `relative` file.
    pub fn file(&self, relative: &str) -> Option<PathBuf> {
        self.candidates(relative).into_iter().next()
    }

    /// Every app layer's `relative` file, highest first: what to fall back
    /// on.
    pub fn candidates(&self, relative: &str) -> Vec<PathBuf> {
        self.layers
            .iter()
            .rev()
            .filter(|layer| layer.role == Role::App)
            .map(|layer| layer.path.join(relative))
            .filter(|path| disk::is_file(path))
            .collect()
    }

    /// Every layer's `main.luau` for the mod `name`, highest first: under
    /// `mods/<name>/`, or the root of a single-mod package of that name.
    pub fn mod_candidates(&self, name: &str) -> Vec<PathBuf> {
        if let Some(entry) = self.entries.get(name) {
            return vec![entry.mod_file()];
        }
        // Only a mod name, never a path out of the `mods` folders.
        if !crate::style::valid_name(name) {
            return Vec::new();
        }
        let relative = format!("mods/{name}/main.luau");
        self.layers
            .iter()
            .rev()
            .filter(|layer| layer.brings_mod(name))
            .filter_map(|layer| {
                let path = if layer.single_mod() {
                    let folder = layer.path.file_name()?.to_str()?;
                    (mod_name(folder) == name).then(|| layer.path.join("main.luau"))?
                } else {
                    layer.path.join(&relative)
                };
                disk::is_file(&path).then_some(path)
            })
            .collect()
    }

    /// Every layer's `relative` file, lowest first.
    pub fn files(&self, relative: &str) -> Vec<PathBuf> {
        let dir = Path::new(relative)
            .parent()
            .and_then(Path::to_str)
            .unwrap_or_default();
        self.folder_layers(dir)
            .map(|layer| layer.join(relative))
            .filter(|path| disk::is_file(path))
            .collect()
    }

    /// Whether a package the user installed draws a component in place of
    /// another layer's, as they agreed ([`Replaces`]): every mod that uses
    /// that name, the shell too, then runs the package's code as its own.
    /// One only a package has is there for whoever asks for it.
    pub fn package_replaces_component(&self) -> bool {
        let mut seen = BTreeMap::<String, usize>::new();
        let mut brought = Vec::new();
        for layer in &self.layers {
            if layer.single_mod() || !layer.brings("components") {
                continue;
            }
            let installed = layer.role == Role::Package && layer.replaces != Replaces::Any;
            for (name, path) in
                files_in(std::iter::once(layer.path.as_path()), "components", "luau")
            {
                *seen.entry(name.clone()).or_default() += 1;
                if installed {
                    brought.push((name, path));
                }
            }
        }
        let used = self.components("components", "luau");
        brought
            .iter()
            .any(|(name, path)| seen.get(name) > Some(&1) && used.get(name) == Some(path))
    }

    /// Each folder under `dir` holding `marker`, by name; a higher layer's
    /// folder replaces a lower one's of the same name. A single-mod package
    /// is a folder under `mods`.
    pub fn folders(&self, dir: &str, marker: &str) -> BTreeMap<String, PathBuf> {
        let mut found = BTreeMap::new();
        for layer in &self.layers {
            if !layer.brings(dir) {
                continue;
            }
            if layer.single_mod() {
                if dir == "mods"
                    && disk::is_file(&layer.path.join(marker))
                    && let Some(name) = layer.path.file_name().and_then(|name| name.to_str())
                    && layer.brings_mod(&mod_name(name))
                {
                    found.insert(mod_name(name), layer.path.clone());
                }
                continue;
            }
            let Ok(entries) = disk::list(&layer.path.join(dir)) else {
                continue;
            };
            for path in entries {
                // A folder being created has no marker yet.
                if !disk::is_file(&path.join(marker)) {
                    continue;
                }
                if let Some(name) = path.file_name().and_then(|name| name.to_str())
                    && (dir != "mods" || layer.brings_mod(name))
                {
                    found.insert(name.to_owned(), path.clone());
                }
            }
        }
        for (name, entry) in &self.entries {
            let path = match dir {
                "mods" => entry.path.clone(),
                // A scratch or received window runs the folder's mod alone:
                // never a provider it ships, which nothing reviewed.
                "providers"
                    if matches!(
                        entry.namespace.as_str(),
                        crate::entries::RECEIVED | crate::entries::TRYOUT | crate::entries::SCRATCH
                    ) =>
                {
                    continue;
                },
                "providers" => entry.provider_dir(),
                _ => continue,
            };
            if disk::is_file(&path.join(marker)) {
                found.insert(name.clone(), path);
            }
        }
        found
    }

    pub fn set_entries(&mut self, entries: BTreeMap<String, crate::entries::Entry>) {
        self.sent_states
            .retain(|name, _| entries.contains_key(name));
        self.entries = entries;
        self.on_mount.clear();
    }

    pub(crate) fn set_sent_states(
        &mut self,
        sent_states: BTreeMap<String, crate::workspace::SentState>,
    ) {
        self.sent_states = sent_states;
    }

    pub(crate) fn sent_states(&self) -> &BTreeMap<String, crate::workspace::SentState> {
        &self.sent_states
    }

    pub fn external_entries(&self) -> &BTreeMap<String, crate::entries::Entry> {
        &self.entries
    }

    pub fn on_mount(&self) -> &BTreeSet<String> {
        &self.on_mount
    }

    /// Has a live window load the mods named by `patterns` only when they are
    /// first mounted without an `id`, sent a message or given a window: for
    /// mods an app shows only as instances (`ui.mount { name, id = .. }`,
    /// which load by themselves), whose own copy would run unseen. A `*` at
    /// a pattern's end stands for any ending. Such a mod fills no region,
    /// adds no tab and hears no topic until then. Checks load them all.
    #[must_use]
    pub fn loading_on_mount(mut self, patterns: impl IntoIterator<Item = String>) -> Self {
        self.lazy = patterns.into_iter().collect();
        self
    }

    /// Whether the mod `name` waits for its first use to load.
    pub(crate) fn loads_on_mount(&self, name: &str) -> bool {
        if self.entries.contains_key(name) {
            return self.on_mount.contains(name);
        }
        self.lazy
            .iter()
            .any(|pattern| match pattern.strip_suffix('*') {
                Some(start) => name.starts_with(start),
                None => name == pattern,
            })
    }

    /// Each file `dir/<name>.<extension>`, by name; a higher layer's file
    /// replaces a lower one's, but for components.
    pub fn entries(&self, dir: &str, extension: &str) -> BTreeMap<String, PathBuf> {
        if dir.split('/').next() == Some("components") {
            return self.components(dir, extension);
        }
        files_in(self.folder_layers(dir), dir, extension)
    }

    /// The components in `dir`, by name: a package's is used in place of the
    /// app's only where [`Replaces`] says so.
    ///
    /// In an app with chats an installed package's never is, whatever the
    /// user agreed to: one in the place of, say, `agent-chat` would run as a
    /// part of the app's shell, which reads the chats, sends to them and
    /// answers what their agents ask. A component also runs with what the mod
    /// that uses it was allowed, so where two packages bring one name, it is
    /// the one's allowed all the others are; nobody's when neither is. A
    /// package's own mods use its own ([`Roots::packaged_components`]).
    fn components(&self, dir: &str, extension: &str) -> BTreeMap<String, PathBuf> {
        let layers: Vec<_> = self
            .layers
            .iter()
            .filter(|layer| !layer.single_mod() && layer.brings(dir))
            .map(|layer| {
                let files = files_in(std::iter::once(layer.path.as_path()), dir, extension);
                (layer, files)
            })
            .collect();
        let own: BTreeSet<String> = layers
            .iter()
            .filter(|(layer, _)| layer.role != Role::Package)
            .flat_map(|(_, files)| files.keys().cloned())
            .collect();
        let asks = self.has_chats() || self.host_permissions().is_some();
        let mut found = BTreeMap::new();
        let mut added: BTreeMap<String, Vec<(Grants, PathBuf)>> = BTreeMap::new();
        for (layer, files) in layers {
            let plugin = layer.plugin.filter(|_| asks);
            for (name, path) in files {
                if let Some(grants) = plugin {
                    added.entry(name).or_default().push((grants, path));
                } else if dir != "components" || layer.brings_component(&name, &own) {
                    found.insert(name, path);
                }
            }
        }
        for (name, by) in added {
            if found.contains_key(&name) {
                tracing::warn!("a package's component {name} is left out: the app has one");
                continue;
            }
            let allowed_all = |grants: &Grants| by.iter().all(|(other, _)| grants.covers(*other));
            match by.iter().find(|(grants, _)| allowed_all(grants)) {
                Some((_, path)) => {
                    found.insert(name, path.clone());
                },
                None => tracing::warn!(
                    "the component {name} is left out: packages allowed different things bring it"
                ),
            }
        }
        found
    }

    /// The same, in single-mod packages too: what such a package ships
    /// beside its `main.luau` (its `icons/`) is the app's as much.
    pub fn entries_everywhere(&self, dir: &str, extension: &str) -> BTreeMap<String, PathBuf> {
        let layers = self
            .layers
            .iter()
            .filter(move |layer| layer.brings(dir))
            .map(|layer| layer.path.as_path());
        files_in(layers, dir, extension)
    }

    /// Each layer's folder `dir`, where it has one, lowest first.
    pub(crate) fn dirs(&self, dir: &str) -> Vec<PathBuf> {
        self.folder_layers(dir)
            .map(|layer| layer.join(dir))
            .filter(|path| disk::is_dir(path))
            .collect()
    }

    /// The layers laid out like an app folder, all but single-mod packages,
    /// that bring what is under `dir` (`""` for the folder's own files).
    fn folder_layers(&self, dir: &str) -> impl Iterator<Item = &Path> {
        self.layers
            .iter()
            .filter(move |layer| !layer.single_mod() && layer.brings(dir))
            .map(|layer| layer.path.as_path())
    }
}

/// The mod a single-mod package's folder `name` holds: lowercased, with
/// anything a mod name cannot hold, such as the dot in `my.mod`, as `-`.
pub fn mod_name(name: &str) -> String {
    name.chars()
        .map(|c| match c.to_ascii_lowercase() {
            c @ ('a'..='z' | '0'..='9' | '-' | '_') => c,
            _ => '-',
        })
        .collect()
}

impl From<&Path> for Roots {
    fn from(root: &Path) -> Self {
        Self::new([root.to_owned()])
    }
}

impl From<PathBuf> for Roots {
    fn from(root: PathBuf) -> Self {
        Self::new([root])
    }
}

impl fmt::Display for Roots {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, layer) in self.layers().enumerate() {
            if index > 0 {
                f.write_str(" + ")?;
            }
            write!(f, "{}", layer.display())?;
        }
        Ok(())
    }
}

/// Each file `dir/<name>.<extension>` in `layers`, lowest first, by name: a
/// higher layer's replaces a lower one's.
fn files_in<'a>(
    layers: impl Iterator<Item = &'a Path>,
    dir: &str,
    extension: &str,
) -> BTreeMap<String, PathBuf> {
    let mut found = BTreeMap::new();
    for layer in layers {
        let Ok(entries) = disk::list(&layer.join(dir)) else {
            continue;
        };
        for path in entries {
            if !disk::is_file(&path) || path.extension().is_none_or(|found| found != extension) {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            found.insert(name.to_owned(), path.clone());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use {crate::Roots, std::fs};

    #[test]
    fn a_directory_with_the_right_suffix_cannot_shadow_a_lower_file() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let low = dir.path().join("low");
        let high = dir.path().join("high");
        fs::create_dir_all(low.join("components"))?;
        fs::create_dir_all(high.join("components/card.luau"))?;
        let card = low.join("components/card.luau");
        fs::write(&card, "lower")?;
        fs::write(high.join("components/card.txt"), "ignored")?;
        let roots = Roots::new([low, high]);
        assert_eq!(
            roots.entries("components", "luau"),
            [("card".into(), card)].into()
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_file_link_overrides_until_its_target_goes_away() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let low = dir.path().join("low");
        let high = dir.path().join("high");
        fs::create_dir_all(low.join("components"))?;
        fs::create_dir_all(high.join("components"))?;
        let lower = low.join("components/card.luau");
        let link = high.join("components/card.luau");
        let target = high.join("upper");
        fs::write(&lower, "lower")?;
        fs::write(&target, "upper")?;
        std::os::unix::fs::symlink(&target, &link)?;
        let roots = Roots::new([low, high]);
        assert_eq!(roots.entries("components", "luau")["card"], link);
        fs::remove_file(target)?;
        assert_eq!(roots.entries("components", "luau")["card"], lower);
        Ok(())
    }
}
