//! Host-selected miniapps outside the app's normal layers.

mod check;
mod files;
mod rehearse;
mod scenarios;
mod typecheck;
mod views;

pub use {
    check::{Diagnostic, Severity, check, check_in},
    files::EntryFiles,
    rehearse::{Rehearsal, Rehearsed, rehearse, rehearse_entry},
    scenarios::CheckOptions,
    typecheck::typecheck,
    views::ViewSnapshot,
};

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Whether a root may build source on the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildPolicy {
    Cargo,
    #[default]
    PrebuiltOnly,
}

/// Permissions for an external root. Defaults suit end-user miniapps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RootPolicy {
    pub build: BuildPolicy,
    pub allow_process: bool,
    pub allow_socket: bool,
    /// Whether its wasm providers may use the `http` capability: off, one
    /// that lists it is refused, whatever hosts it names.
    pub allow_http: bool,
    /// Whether its wasm providers may use the `tcp` capability.
    pub allow_tcp: bool,
    /// Whether its wasm providers may use the `exec` capability.
    pub allow_exec: bool,
    /// Whether its wasm providers may use the `files` capability.
    pub allow_files: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub namespace: String,
    pub path: PathBuf,
    pub root: PathBuf,
    pub policy: RootPolicy,
}

/// The namespace of a mod opened from a folder in a window with scratch
/// state (`app:window` with `state = "scratch"`): the app's own, never an
/// embedder's.
pub const SCRATCH: &str = "scratch";

/// The namespace of a mod someone else sent, which runs confined: it reads
/// nothing of the app's, opens nothing and sends nothing out. The app's own,
/// never an embedder's. See [`Entries::add_received`].
pub const RECEIVED: &str = "received";
/// A confined, disposable copy. Neither it nor its children are saved.
pub const TRYOUT: &str = "tryout";

/// Whether `name` is a received mod's (`received:<id>`), a mounted copy of
/// one, or an instance one drew: what the window must run no command, open
/// no window and drive no page for.
pub fn is_received(name: &str) -> bool {
    crate::received::home(name).is_some()
}

/// Whether what `from` drew may hand a dragged thing to what `to` drew, or
/// hear it pass over: a received mod drags only within itself, and hears
/// nothing the app's own mods or another received one carry.
pub fn carries_to(from: &str, to: &str) -> bool {
    crate::received::home(from) == crate::received::home(to)
}

/// Whether `name` is a scratch mod's (`scratch:<id>`) or an instance owned
/// by one (`scratch:<id>/...`).
pub fn is_scratch(name: &str) -> bool {
    name.strip_prefix(SCRATCH)
        .is_some_and(|rest| rest.starts_with(':'))
}

/// A cloneable, thread-safe handle for host-selected entries. Roots set policy;
/// discovery/filtering belongs to the host, which calls `add_entry` for each.
#[derive(Clone, Default)]
pub struct Entries(Arc<Mutex<Registry>>);

#[derive(Default)]
struct Registry {
    roots: BTreeMap<String, (PathBuf, RootPolicy)>,
    entries: BTreeMap<String, Entry>,
    /// Preloaded `state.json` for received entries, read off the main thread.
    sent_states: BTreeMap<String, crate::workspace::SentState>,
    on_mount: BTreeSet<String>,
    changed: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Embedded entries, written once the host knows its cache folder.
    files: files::Pending,
    /// What each entry's view last drew.
    views: BTreeMap<String, ViewSnapshot>,
}

impl Entries {
    /// Registers a namespace and its policy; does not scan the directory.
    pub fn add_root(
        &self,
        namespace: &str,
        path: impl Into<PathBuf>,
        policy: RootPolicy,
    ) -> Result<(), String> {
        if !valid_namespace(namespace) {
            return Err(format!("invalid or reserved entry namespace `{namespace}`"));
        }
        let path = std::path::absolute(path.into()).map_err(|e| e.to_string())?;
        let changed = {
            let mut registry = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for entry in registry
                .entries
                .values_mut()
                .filter(|e| e.namespace == namespace)
            {
                entry.root = path.clone();
                entry.policy = policy.clone();
            }
            registry.roots.insert(namespace.to_owned(), (path, policy));
            registry.changed.clone()
        };
        if let Some(changed) = changed {
            changed();
        }
        Ok(())
    }

    pub fn remove_root(&self, namespace: &str) {
        let changed = {
            let mut registry = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            registry.roots.remove(namespace);
            registry
                .entries
                .retain(|_, entry| entry.namespace != namespace);
            registry
                .sent_states
                .retain(|name, _| name.split_once(':').is_none_or(|(ns, _)| ns != namespace));
            registry.files.forget_root(namespace);
            registry
                .views
                .retain(|name, _| name.split_once(':').is_none_or(|(ns, _)| ns != namespace));
            registry.changed.clone()
        };
        if let Some(changed) = changed {
            changed();
        }
    }

    /// Adds/replaces one selected entry. Its path need not be inside the root:
    /// only the trusted embedder has this handle, never a guest.
    pub fn add_entry(
        &self,
        namespace: &str,
        id: &str,
        path: impl Into<PathBuf>,
    ) -> Result<(), String> {
        if !plain_name(id) {
            return Err(format!("invalid entry id `{id}`"));
        }
        let path = std::path::absolute(path.into()).map_err(|e| e.to_string())?;
        let changed = {
            let mut registry = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (root, policy) = registry
                .roots
                .get(namespace)
                .cloned()
                .ok_or_else(|| format!("no entry root `{namespace}`"))?;
            registry.files.forget(namespace, id);
            let name = format!("{namespace}:{id}");
            registry.entries.insert(name.clone(), Entry {
                name,
                namespace: namespace.to_owned(),
                path,
                root,
                policy,
            });
            registry.changed.clone()
        };
        if let Some(changed) = changed {
            changed();
        }
        Ok(())
    }

    /// Adds the mod in `path` as `scratch:<id>`: its mod alone, with the
    /// default policy, and no provider it ships ever runs. Its name, or why
    /// not.
    pub fn add_scratch(&self, id: &str, path: impl Into<PathBuf>) -> Result<String, String> {
        self.add_alone(SCRATCH, id, path.into(), None)
    }

    /// Adds the mod in `path`, which someone else sent, as `received:<id>`:
    /// its mod alone, confined, and no provider it ships ever runs. Its
    /// state is saved as any mod's, and starts as the `state.json` beside
    /// `path` says ([`crate::Workspace::window_state`]). Its name, or why not.
    pub fn add_received(&self, id: &str, path: impl Into<PathBuf>) -> Result<String, String> {
        let path = path.into();
        let sent = crate::workspace::SentState::load(&path);
        self.add_alone(RECEIVED, id, path, sent)
    }

    /// Confined as a received entry, with an in-memory snapshot and no persistence.
    pub fn add_tryout(
        &self,
        id: &str,
        path: PathBuf,
        state: &serde_json::Value,
    ) -> Result<String, String> {
        let sent = match state {
            serde_json::Value::Null => None,
            serde_json::Value::Object(parts) => {
                Some(crate::workspace::SentState::new(parts.clone()))
            },
            _ => return Err("expected a window snapshot".into()),
        };
        self.add_alone(TRYOUT, id, path, sent)
    }

    /// Adds a mod under one of the app's own namespaces, which no root
    /// registers.
    fn add_alone(
        &self,
        namespace: &str,
        id: &str,
        path: PathBuf,
        sent: Option<crate::workspace::SentState>,
    ) -> Result<String, String> {
        if !plain_name(id) {
            return Err(format!("invalid entry id `{id}`"));
        }
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let name = format!("{namespace}:{id}");
        let changed = {
            let mut registry = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            registry.files.forget(namespace, id);
            registry.entries.insert(name.clone(), Entry {
                name: name.clone(),
                namespace: namespace.to_owned(),
                root: path.clone(),
                path,
                policy: RootPolicy::default(),
            });
            if let Some(sent) = sent {
                registry.sent_states.insert(name.clone(), sent);
            } else {
                registry.sent_states.remove(&name);
            }
            registry.changed.clone()
        };
        if let Some(changed) = changed {
            changed();
        }
        Ok(name)
    }

    pub fn remove_entry(&self, namespace: &str, id: &str) {
        let changed = {
            let mut registry = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let key = format!("{namespace}:{id}");
            registry.entries.remove(&key);
            registry.sent_states.remove(&key);
            registry.views.remove(&key);
            registry.files.forget(namespace, id);
            registry.changed.clone()
        };
        if let Some(changed) = changed {
            changed();
        }
    }

    pub fn snapshot(&self) -> BTreeMap<String, Entry> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entries
            .clone()
    }

    /// Snapshot both registered entries and the `on_mount` deferral set under
    /// one lock so hosts can detect any change that [`Self::apply`] copies.
    pub fn state_snapshot(&self) -> (BTreeMap<String, Entry>, BTreeSet<String>) {
        let registry = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (registry.entries.clone(), registry.on_mount.clone())
    }

    /// Wakes an embedding event loop after registry changes, outside the lock.
    pub fn on_change(&self, callback: impl Fn() + Send + Sync + 'static) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .changed = Some(Arc::new(callback));
    }

    /// Replaces the set of fully qualified entry names (for example
    /// `acme:notes`) whose singleton loads on first mount, direct message
    /// or separate window. Applies across removals and replacements. Keyed
    /// instances load independently. Keep entries with startup work, global
    /// keys or subscriptions that must hear every event eager. Headless
    /// checks still load all entries.
    pub fn set_on_mount(&self, names: impl IntoIterator<Item = String>) {
        let names = names.into_iter().collect();
        let changed = {
            let mut registry = self
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if registry.on_mount == names {
                return;
            }
            registry.on_mount = names;
            registry.changed.clone()
        };
        if let Some(changed) = changed {
            changed();
        }
    }

    pub fn apply(&self, mut roots: crate::Roots) -> crate::Roots {
        let registry = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        roots.set_entries(registry.entries.clone());
        roots.set_sent_states(registry.sent_states.clone());
        roots.on_mount.clone_from(&registry.on_mount);
        roots
    }
}

fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
}

fn valid_namespace(name: &str) -> bool {
    plain_name(name)
        && !matches!(
            name,
            "app"
                | "provider"
                | "topic"
                | "demo"
                | "component"
                | "shell"
                | "parent"
                | RECEIVED
                | TRYOUT
                | SCRATCH
        )
}

/// A plain module name, or exactly one namespace and id separated by `:`.
pub fn module_name(name: &str) -> bool {
    match name.split_once(':') {
        Some((namespace, id)) => {
            (matches!(namespace, RECEIVED | TRYOUT | SCRATCH) || valid_namespace(namespace))
                && plain_name(id)
        },
        None => crate::style::valid_name(name),
    }
}

/// Status of an attempted revision. `stale` means the last good one still runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryStatus {
    pub name: String,
    pub kind: EntryKind,
    pub state: EntryState,
    pub error: Option<String>,
    pub revision: u64,
    /// What the entry's views drew wrong last (a warning sign in each
    /// element's place), its instances' included; empty once they draw
    /// cleanly. Sent again only when this changes.
    pub view_errors: Vec<crate::ViewDiagnostic>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Mod,
    Provider,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryState {
    Ok,
    Building,
    Stale,
    Failed,
}

pub type EntryStatuses = Arc<dyn Fn(EntryStatus) + Send + Sync>;

impl Entry {
    pub fn provider_dir(&self) -> PathBuf {
        self.path.join("provider")
    }

    pub fn mod_file(&self) -> PathBuf {
        self.path.join("main.luau")
    }

    /// `style.luau`, whose `rules` apply only to what this entry draws.
    pub fn style_file(&self) -> PathBuf {
        self.path.join("style.luau")
    }

    /// `components/<name>.luau`, which this entry's `use` finds before the
    /// app's components of the same name.
    pub fn components(&self) -> BTreeMap<String, PathBuf> {
        components(&self.path)
    }

    /// Whether `path` is a file the app loads this entry from, there or not.
    pub fn loads_from(&self, path: &Path) -> bool {
        let component = || {
            path.parent() == Some(&self.path.join("components"))
                && path.extension().is_some_and(|ext| ext == "luau")
        };
        path == self.mod_file()
            || path == self.style_file()
            || path == self.provider_dir().join("provider.toml")
            || component()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// Each `components/<name>.luau` under an entry's folder, by name.
pub(crate) fn components(folder: &Path) -> BTreeMap<String, PathBuf> {
    let Ok(read) = crate::disk::list(&folder.join("components")) else {
        return BTreeMap::new();
    };
    read.into_iter()
        .filter(|path| {
            crate::disk::is_file(path) && path.extension().is_some_and(|ext| ext == "luau")
        })
        .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path.clone())))
        .collect()
}
