//! Packages: mods, providers, components, and styles others publish as git
//! repositories. `moonframe mod install github.com/owner/repo` clones
//! one into `packages/<host>/<owner>/<repo>` in the user's folder and lists
//! it in `packages.toml` there; each enabled package is laid between the
//! built-in app and the user's own folder (see [`Roots`]).
//!
//! A repository is either one mod, with `main.luau` at its root, or laid
//! out like an app folder: `mods/`, `providers/`, `components/`, and
//! `style.luau`. A package never replaces the shell. It can ship source,
//! images and sandboxed WebAssembly provider components.
//!
//! A repository with a `moonframe.toml` naming an `[app]` is a whole app:
//! its own shell, mods, and the packages it requires. It installs into a
//! profile of its own (`moonframe app install`, see `profiles`), never over
//! the user's starter app. One with a `[plugin]` instead is a plugin that
//! says what it asks to do with the app's chats (see [`permissions`]).
//!
//! [`Roots`]: moonframe_core::Roots

// keep-sorted start
mod cli;
mod consent;
mod contents;
mod create;
mod git;
mod install;
mod linked_requires;
mod manifest;
pub mod needs;
pub(crate) mod permissions;
pub mod plugins;
mod publish;
mod replaced;
pub mod repositories;
mod source;
pub(crate) mod unasked;
// keep-sorted end

pub use {
    cli::{all_mods, approve, run, update as print_update},
    contents::Contents,
    create::git_init,
    install::{install, installed, link, link_shipped},
    manifest::{App, valid_name, valid_scheme},
    permissions::{declare as declare_permissions, granting_declared},
    replaced::REPLACES_FILE,
    source::beside,
    unasked::UNASKED_FILE,
};
pub(crate) use {
    create::create,
    install::{Approve, Updated, remove, set_enabled, update},
    manifest::valid_title,
    replaced::allow as allow_replacing,
};

use {
    moonframe_core::AppLayer,
    serde::{Deserialize, Serialize},
    source::Source,
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        io::ErrorKind,
        path::{Path, PathBuf},
    },
};

/// The list of installed packages, in the user's folder.
pub const FILE: &str = "packages.toml";
/// Where packages are cloned, in the user's folder.
const DIR: &str = "packages";
/// What makes a package a whole app, or says what a plugin asks for, at its
/// root.
pub const MANIFEST: &str = "moonframe.toml";

/// `packages.toml`.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(default)]
    package: BTreeMap<String, Entry>,
}

/// A package, by its id: `github.com/owner/repo`, or `local/<folder>` for
/// a linked folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    /// Where it is cloned from, or the linked folder.
    url: String,
    /// The branch, tag, or commit it follows; the remote's default branch
    /// if none.
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    reference: Option<String>,
    /// A folder used in place rather than a clone, for developing a package.
    #[serde(default, skip_serializing_if = "is_false")]
    link: bool,
    /// Copied from the app's own shipped plugins rather than cloned from git.
    #[serde(default, skip_serializing_if = "is_false")]
    bundled: bool,
    #[serde(default = "enabled")]
    enabled: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn enabled() -> bool {
    true
}

impl Entry {
    fn folder(&self, user: &Path, id: &str) -> PathBuf {
        if self.link {
            PathBuf::from(&self.url)
        } else {
            user.join(DIR).join(id)
        }
    }

    /// Only says that the user turned off a plugin that ships on: there is
    /// no copy of it. An older Moonframe reads it as a package that is off.
    fn only_off(&self, user: &Path, id: &str) -> bool {
        self.bundled && !self.enabled && !self.folder(user, id).is_dir()
    }
}

impl List {
    fn read(user: &Path) -> Result<Self, String> {
        let path = user.join(FILE);
        match fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))
            },
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("cannot read {}: {error}", path.display())),
        }
    }

    fn write(&self, user: &Path) -> Result<(), String> {
        save(user, FILE, self)
    }

    /// The id of the package linked from `folder`, if one is.
    fn linked(&self, folder: &Path) -> Option<String> {
        self.package
            .iter()
            .find(|(_, entry)| entry.link && Path::new(&entry.url) == folder)
            .map(|(id, _)| id.clone())
    }

    /// Where linked packages sit inside `folder`, relative to it: what an
    /// app shipped beside it and the profile linked, whether or not its
    /// new version still requires them, since they stay live layers.
    fn links_inside(&self, folder: &Path) -> Vec<PathBuf> {
        let root = folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
        self.package
            .values()
            .filter(|entry| entry.link)
            .filter_map(|entry| Path::new(&entry.url).strip_prefix(&root).ok())
            .filter(|inside| !inside.as_os_str().is_empty())
            .map(Path::to_owned)
            .collect()
    }

    /// The id `query` names: an id, a source, or the end of one id, such as
    /// `my-mod` for `github.com/someone/my-mod`.
    fn find(&self, query: &str) -> Result<String, String> {
        if self.package.contains_key(query) {
            return Ok(query.to_owned());
        }
        if let Ok(source) = Source::parse(query)
            && self.package.contains_key(&source.id)
        {
            return Ok(source.id);
        }
        let suffix = format!("/{}", query.trim_matches('/')).to_lowercase();
        let found: Vec<&String> = self
            .package
            .keys()
            .filter(|id| id.to_lowercase().ends_with(&suffix))
            .collect();
        match found.as_slice() {
            [id] => Ok((*id).clone()),
            [] => Err(format!(
                "no package `{query}` is installed; see `moonframe mod list`"
            )),
            many => Err(format!(
                "`{query}` could be {}",
                many.iter()
                    .map(|id| id.as_str())
                    .collect::<Vec<_>>()
                    .join(" or ")
            )),
        }
    }
}

/// Writes `list` as `file` in `user`, whole or not at all.
fn save(user: &Path, file: &str, list: &impl Serialize) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_TMP: AtomicU64 = AtomicU64::new(0);
    let path = user.join(file);
    let text = toml::to_string(list).map_err(|error| error.to_string())?;
    fs::create_dir_all(user).map_err(|error| format!("{}: {error}", user.display()))?;
    let seq = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let temp = user.join(format!(".{file}.{}-{seq}.tmp", std::process::id()));
    let body = format!("# Written by `moonframe mod`.\n\n{text}");
    if let Err(error) = fs::write(&temp, body).and_then(|()| fs::rename(&temp, &path)) {
        let _ = fs::remove_file(&temp);
        return Err(format!("{}: {error}", path.display()));
    }
    Ok(())
}

/// Whether `user` (the app's own folder or profile folder) contains an
/// installed (cloned, non-linked) app package in `packages.toml`.
///
/// Fails closed to `true` if `packages.toml` exists but cannot be parsed so
/// opt-in prompts (such as Tailor's local logging ask) are never skipped.
pub(crate) fn has_installed_app(user: &Path) -> bool {
    if !user.join(FILE).exists() {
        return false;
    }
    let Ok(list) = List::read(user) else {
        return true;
    };
    list.package.iter().any(|(id, entry)| {
        if !entry.enabled || entry.link {
            return false;
        }
        let folder = entry.folder(user, id);
        !matches!(App::read(&folder), Ok(None))
    })
}

/// The folders of the enabled packages, in the order they are laid: by id.
/// A broken `packages.toml` is logged and loads none. An app package is
/// laid on its own, above the others, when `apps` allows one (in a
/// profile); otherwise it is left out.
/// The folder of every package installed or linked in `user`, enabled or
/// not, apps among them: where a provider an installed package brought
/// runs from.
pub fn package_folders(user: &Path) -> Vec<PathBuf> {
    List::read(user)
        .map(|list| {
            let mut folders: Vec<PathBuf> = list
                .package
                .iter()
                .map(|(id, entry)| entry.folder(user, id))
                .collect();
            folders.extend(linked_requires::all_from_list(&list, user));
            folders
        })
        .unwrap_or_default()
}

/// The folders used in place as packages in `user` and enabled, apps left
/// out: a mod someone develops, or one an app ships beside it.
pub fn linked_folders(user: &Path) -> Vec<PathBuf> {
    let list = List::read(user).unwrap_or_default();
    let linked = (list.package.into_values()).filter(|entry| entry.link && entry.enabled);
    linked
        .map(|entry| PathBuf::from(entry.url))
        .filter(|folder| matches!(App::read(folder), Ok(None)))
        .collect()
}

pub fn enabled_layers(user: &Path, apps: bool) -> (Vec<PathBuf>, Option<AppLayer>) {
    let list = match List::read(user) {
        Ok(list) => list,
        Err(problem) => {
            tracing::warn!("no packages: {problem}");
            return (Vec::new(), None);
        },
    };
    let mut folders = BTreeMap::new();
    let mut app: Option<AppLayer> = None;
    let mut linked_app: Option<(PathBuf, App)> = None;
    for (id, entry) in list.package.iter().filter(|(_, entry)| entry.enabled) {
        let folder = entry.folder(user, id);
        if !folder.is_dir() {
            tracing::warn!("package folder {} is missing", folder.display());
            continue;
        }
        match App::read(&folder) {
            Ok(None) => {
                folders.insert(id.clone(), folder);
            },
            Ok(Some(_)) if !apps => {
                tracing::warn!("{id} is an app: it runs in a profile of its own");
            },
            Ok(Some(_)) if app.is_some() => {
                tracing::warn!("{id} is a second app in one profile; left out");
            },
            Ok(Some(manifest)) => {
                app = Some(AppLayer {
                    path: folder.clone(),
                    keep: manifest.keep.clone(),
                });
                if entry.link {
                    linked_app = Some((folder, manifest));
                }
            },
            Err(problem) => tracing::warn!("{problem}"),
        }
    }
    if let Some((folder, manifest)) = linked_app {
        for (id, path) in linked_requires::unlisted_with_ids(&list, user, &folder, &manifest) {
            folders.insert(id, path);
        }
    }
    (folders.into_values().collect(), app)
}

/// The id `source` installs as, as `moonframe mod list` shows it.
pub fn source_id(source: &str) -> Result<String, String> {
    Source::parse(source).map(|source| source.id)
}

/// Whether the package `id` is installed in `user`.
pub fn has(user: &Path, id: &str) -> Result<bool, String> {
    Ok(List::read(user)?.package.contains_key(id))
}

/// Whether `folder` is linked as a package in `user`.
pub fn linked(user: &Path, folder: &Path) -> Result<bool, String> {
    Ok(List::read(user)?.linked(folder).is_some())
}

/// Whether every package in `user` is a linked folder: none was cloned.
pub fn links_only(user: &Path) -> Result<bool, String> {
    Ok(List::read(user)?.package.values().all(|entry| entry.link))
}

/// `text`, from a package, safe to print: control characters, such as a
/// terminal escape that could redraw the approval prompt, and invisible
/// ones, such as a right-to-left override that could disguise a name, are
/// shown escaped instead of sent to the terminal.
pub fn printable(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() || invisible(c) {
            shown.extend(c.escape_unicode());
        } else {
            shown.push(c);
        }
    }
    shown
}

/// Characters that print as nothing but change what is around them:
/// direction marks, overrides and isolates, and zero-width ones.
fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// The built-in providers that trust the mods named in their `[settings]`
/// with privileged messages, and the keys that name them: start coding
/// agents that run as the user (acp's `starters`, and `allow`, whose keys
/// are mods whose agents' tools go unasked), save files (docs), commit and
/// push (git), ask for a Keychain item or reach an SSH host (usage). Their
/// manifests are compiled in so the names are known wherever the command
/// runs from. A native provider that gates on mod names belongs here.
/// Settings keys a provider uses to gate privileged messages by mod name.
const GATE_KEYS: &[&str] = &[
    // keep-sorted start
    "accounts",
    "adders",
    "allow",
    "apps",
    "askers",
    "components",
    "editors",
    "env",
    "files",
    "folders",
    "keepers",
    "launchers",
    "managers",
    "openers",
    "owners",
    "readers",
    "recorders",
    "runners",
    "scheduler",
    "starters",
    "talkers",
    "within",
    "writers",
    // keep-sorted end
];

/// The key that names components and the mods that draw them, as
/// `<mod>/<component>` (location's): listed as the mod, whose name may end
/// in `*`, and as `components/<component>`.
const COMPONENTS: &str = "components";

/// How [`writers_over`] lists a component the app draws, by name ([`replaced`]). Its mods,
/// the shell first, run what it says as their own, so a package's component
/// of that name has every right they have.
const DRAWN: &str = "drawn/";

/// How [`writers_over`] lists a mod that an app's provider trusts only as the
/// app's shell mounts it (`agents#shown`), by its name. Before these were
/// asked about, a package that brought one was not, so the answer is kept
/// ([`replaced`]) and the app's own is used without it.
const MOUNTED: &str = "mounted/";

/// The mods the providers of the app folder `app` trust so, and by no other name.
fn mounted(app: &Path) -> BTreeSet<String> {
    let files = fs::read_dir(app.join("providers")).into_iter().flatten();
    let mut found = BTreeSet::new();
    for file in files.flatten() {
        let Ok(text) = fs::read_to_string(file.path().join("provider.toml")) else {
            continue;
        };
        let Ok(manifest) = text.parse::<toml::Table>() else {
            continue;
        };
        let settings = manifest.get("settings").and_then(toml::Value::as_table);
        // Chat names its guarded scheduler page with a single string.
        // Protect the name even when the app's Schedules plugin is off.
        if let Some(page) = settings
            .and_then(|s| s.get("scheduler"))
            .and_then(toml::Value::as_str)
        {
            found.insert(page.to_owned());
        }
        let names: Vec<&str> = GATE_KEYS
            .iter()
            .filter_map(|key| settings?.get(*key)?.as_array())
            .flatten()
            .filter_map(toml::Value::as_str)
            .collect();
        let alone = names.iter().filter_map(|name| name.split_once('#'));
        let alone = alone.filter(|(name, _)| !names.contains(name));
        found.extend(alone.map(|(name, _)| name.to_owned()));
    }
    found
}

/// The components in the app folder `app`, as [`DRAWN`].
fn drawn(app: &Path) -> Vec<String> {
    let files = fs::read_dir(app.join("components")).into_iter().flatten();
    files
        .flatten()
        .filter_map(|file| {
            let name = file.file_name();
            Some(format!("{DRAWN}{}", name.to_str()?.strip_suffix(".luau")?))
        })
        .collect()
}

const GATED: &[(&str, &str, &[&str])] = &[
    // keep-sorted start
    (
        "acp",
        include_str!("../../../app/providers/acp/provider.toml"),
        &["allow", "folders", "starters"],
    ),
    (
        "audio",
        include_str!("../../../app/providers/audio/provider.toml"),
        &["folders", "recorders"],
    ),
    (
        "docs",
        include_str!("../../../app/providers/docs/provider.toml"),
        &["writers"],
    ),
    (
        "feeds",
        include_str!("../../../app/providers/feeds/provider.toml"),
        &["components", "writers"],
    ),
    (
        "files",
        include_str!("../../../app/providers/files/provider.toml"),
        &["readers"],
    ),
    (
        "boards",
        include_str!("../../../apps/simple/providers/boards/provider.toml"),
        &["managers"],
    ),
    (
        "collections",
        include_str!("../../../apps/simple/providers/collections/provider.toml"),
        &["managers"],
    ),
    (
        "git",
        include_str!("../../../app/providers/git/provider.toml"),
        &["writers"],
    ),
    (
        "github",
        include_str!("../../../app/providers/github/provider.toml"),
        &["accounts"],
    ),
    (
        "gitlab",
        include_str!("../../../app/providers/gitlab/provider.toml"),
        &["accounts"],
    ),
    (
        "location",
        include_str!("../../../examples/plugins/location/providers/location/provider.toml"),
        &["components"],
    ),
    (
        "media",
        include_str!("../../../examples/plugins/media/providers/media/provider.toml"),
        &["components"],
    ),
    (
        "memories",
        include_str!("../../../examples/plugins/memories/providers/memories/provider.toml"),
        &["managers"],
    ),
    (
        "speech",
        include_str!("../../../app/providers/speech/provider.toml"),
        &["recorders"],
    ),
    (
        "tailscale",
        include_str!("../../../examples/plugins/tailscale/providers/tailscale/provider.toml"),
        &["writers"],
    ),
    (
        "usage",
        include_str!("../../../app/providers/usage/provider.toml"),
        &["writers"],
    ),
    (
        "voice",
        include_str!("../../../examples/plugins/voice/providers/voice/provider.toml"),
        &["managers", "talkers"],
    ),
    (
        "words",
        include_str!("../../../app/providers/words/provider.toml"),
        &["askers"],
    ),
    // keep-sorted end
];

/// Every mod a built-in or profile provider here may trust with a privileged
/// message: the names under each [`GATED`] provider's keys, plus any
/// [`GATE_KEYS`] (and `[http] grants`) found in the user's or installed
/// packages' `providers/*` manifests, enabled or not (one can be enabled without asking). Which layer
/// wins depends on what is installed, so all of them count.
///
/// `shipped` are the folders of the app that packages in `user` go over, not
/// in `user` themselves ([`shipped`](crate::paths::Folders::shipped)): their
/// providers trust mods too, and leaving them out lets a package take one's
/// place unasked. The components of that app count as well ([`DRAWN`]).
pub fn writers_over(user: &Path, shipped: &[PathBuf]) -> Vec<String> {
    let mut manifests: Vec<(String, &[&str])> = GATED
        .iter()
        .map(|(_, text, keys)| ((*text).to_owned(), *keys))
        .collect();
    let mut folders = vec![user.to_owned()];
    folders.extend_from_slice(shipped);
    let mut apps = shipped.to_vec();
    if let Ok(list) = List::read(user) {
        let packages = list
            .package
            .iter()
            .map(|(id, entry)| entry.folder(user, id));
        for folder in packages {
            if matches!(App::read(&folder), Ok(Some(_))) {
                apps.push(folder.clone());
            }
            folders.push(folder);
        }
        folders.extend(linked_requires::all_from_list(&list, user));
    }
    for folder in &folders {
        let Ok(entries) = fs::read_dir(folder.join("providers")) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path().join("provider.toml");
            if let Ok(text) = fs::read_to_string(path) {
                manifests.push((text, GATE_KEYS));
            }
        }
    }
    let mut writers: Vec<String> = manifests
        .iter()
        .filter_map(|(text, keys)| {
            let manifest = text.parse::<toml::Table>().ok()?;
            let settings = manifest
                .get("settings")
                .and_then(toml::Value::as_table)
                .cloned()
                .unwrap_or_default();
            // The mods that may grant its `http` hosts (`app:allow-http`) or
            // `files` (`app:allow-files`).
            let grants = ["http", "files"].into_iter().filter_map(move |section| {
                manifest
                    .get(section)
                    .and_then(|table| table.get("grants"))
                    .cloned()
            });
            Some(
                keys.iter()
                    .filter_map(move |key| Some((*key, settings.get(*key).cloned()?)))
                    .chain(grants.map(|grants| ("grants", grants))),
            )
        })
        .flatten()
        .flat_map(|(key, value)| match value {
            toml::Value::Array(names) if key == COMPONENTS => names
                .iter()
                .filter_map(|name| name.as_str()?.split_once('/'))
                .flat_map(|(owner, name)| {
                    let owner = (!matches!(owner, "*" | "**")).then(|| owner.to_owned());
                    let leaf = name.rsplit('/').next().unwrap_or(name);
                    owner
                        .into_iter()
                        .chain(std::iter::once(format!("{COMPONENTS}/{leaf}")))
                })
                .collect(),
            // A list of mod names, or a table keyed by them (acp's `allow`).
            toml::Value::Array(names) => names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect(),
            toml::Value::Table(table) => table.keys().cloned().collect(),
            toml::Value::String(name) if key == "scheduler" => vec![name],
            _ => Vec::new(),
        })
        // An instance the shell mounts (`agents#shown`) is the mod before it.
        .map(|name| match name.split_once('#') {
            Some((name, _)) => name.to_owned(),
            None => name,
        })
        .collect();
    writers.extend(apps.iter().flat_map(|app| drawn(app)));
    let mounted = apps.iter().flat_map(|app| mounted(app));
    writers.extend(mounted.map(|name| format!("{MOUNTED}{name}")));
    writers.sort();
    writers.dedup();
    writers
}

/// [`writers_over`] with the compiled-in providers alone.
#[cfg(test)]
fn writers(user: &Path) -> Vec<String> {
    writers_over(user, &[])
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod gate_tests;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
