//! Prepare a shell or opt-in mod edit on the watch thread. Only the workspace can
//! install it, using the state at delivery, after any intervening input.
use {
    crate::{
        Component, MAX_SOURCE, Roots, SHELL, Stylesheet, Workspace,
        component::{Library, LibrarySnapshot},
        words::Words,
        workspace::{DEVTOOLS, DEVTOOLS_ACTIVITY, load::valid_name, scratch},
    },
    std::{
        fs::File,
        io::Read,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex, Weak,
            atomic::{AtomicUsize, Ordering},
        },
    },
};

/// Owned watch context. Clones share the same generation as their workspace.
#[derive(Clone)]
pub struct ShellLoader {
    roots: Roots,
    languages: Vec<unic_langid::LanguageIdentifier>,
    capabilities: std::collections::BTreeMap<String, bool>,
    previews: Option<crate::vm::PreviewCache>,
    pending: Arc<Mutex<Weak<Revision>>>,
    generation: Arc<AtomicUsize>,
}

/// A one-shot set of previews. No Lua state or live module crosses threads.
pub struct PreparedCatalogue(pub(super) Box<Catalogue>);

pub(super) struct Catalogue {
    pub(super) owner: Arc<AtomicUsize>,
    /// The load whose demos `entries` holds; `None` when the reload that
    /// takes them reads the demos itself.
    pub(super) revision: Option<usize>,
    pub(super) library: LibrarySnapshot,
    pub(super) stylesheet: Stylesheet,
    pub(super) entries: Vec<Component>,
    /// What making them compiled, for the demos.
    pub(super) compiled: crate::vm::PreviewCache,
}

/// Runs `work` where nested Luau cannot exhaust the stack: macOS dispatch
/// workers have a small one, too small for debug builds. None if it cannot
/// start, which leaves the work to the normal full reload.
pub(super) fn with_deep_stack<T: Send>(work: impl FnOnce() -> T + Send) -> Option<T> {
    #[cfg(all(target_os = "macos", debug_assertions))]
    {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(8 * 1024 * 1024)
                .spawn_scoped(scope, work)
                .ok()?
                .join()
                .ok()
        })
    }
    #[cfg(not(all(target_os = "macos", debug_assertions)))]
    Some(work())
}

impl PreparedCatalogue {
    pub(super) fn take_if_current(self, workspace: &Workspace) -> Option<Vec<Component>> {
        let candidate = self.0;
        let revision = workspace.shell_generation.load(Ordering::Relaxed);
        (Arc::ptr_eq(&candidate.owner, &workspace.shell_generation)
            && candidate.revision.is_none_or(|made| made == revision)
            && workspace.style_error.is_none()
            && candidate.stylesheet == *workspace.stylesheet
            && workspace.library.matches_snapshot(&candidate.library))
        .then(|| {
            candidate.compiled.install();
            candidate.entries
        })
    }
}

/// A single shell or mod revision. The source and its identity stay together.
pub struct PreparedShell(Arc<Revision>);

struct Revision {
    generation: Arc<AtomicUsize>,
    revision: usize,
    module: Option<String>,
    path: PathBuf,
    source: String,
}

impl PreparedShell {
    /// The mod folder name, or None for the shell. Different destinations
    /// in the same burst always require a full reload.
    pub fn module_name(&self) -> Option<&str> {
        self.0.module.as_deref()
    }

    /// The code it was prepared from, as read from disk.
    pub fn source(&self) -> &str {
        &self.0.source
    }
}

/// Watchers should reset only the evaluated owners' resources.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub enum ShellReload {
    /// A new source was evaluated, including any last-good rollback.
    Applied,
    /// Duplicate notification for the running source.
    Unchanged,
    /// A newer notification or manual reload took precedence.
    Superseded,
    /// The edit cannot be applied in isolation. Reload the whole workspace.
    Full,
}

impl ShellLoader {
    /// Whether a full watcher reload warrants a background preview pass.
    pub fn has_large_catalogue(&self) -> bool {
        self.previews.is_some()
    }

    /// Prepare expensive previews off-thread after a full reload is requested.
    /// Small apps and broken styles stay on the ordinary reload path.
    pub fn prepare_catalogue(&self) -> Option<PreparedCatalogue> {
        self.previews.as_ref()?;
        with_deep_stack(|| self.build_catalogue()).flatten()
    }

    fn build_catalogue(&self) -> Option<PreparedCatalogue> {
        let previews = self.previews.as_ref()?;
        let stylesheet = Workspace::read_stylesheet(&self.roots).ok()?;
        let (words, _) = Words::read(&self.roots, &self.languages);
        let library = Library::read(self.roots.entries("components", "luau"))
            .with_features(&self.capabilities)
            .with_bundled_components(&self.roots)
            .with_words(words);
        previews.install();
        Some(PreparedCatalogue(Box::new(Catalogue {
            owner: self.generation.clone(),
            revision: None,
            library: library.snapshot(),
            entries: library.catalogue(&stylesheet),
            compiled: library.preview_cache(),
            stylesheet,
        })))
    }

    /// Call off the UI thread for each module change. Any unrecognized path,
    /// missing file or mixed burst requires the host's normal full reload.
    pub fn prepare(&self, changed: &Path) -> Option<PreparedShell> {
        self.prepare_path(changed, false)
    }

    /// Opt in to existing single-mod edits as well as shell edits. Prepare
    /// off-thread. Fall back on None or a burst with multiple destinations.
    pub fn prepare_edit(&self, changed: &Path) -> Option<PreparedShell> {
        self.prepare_path(changed, true)
    }

    fn prepare_path(&self, changed: &Path, modules: bool) -> Option<PreparedShell> {
        // A duplicate event may arrive while the window handles the first.
        // Publish a generation only once the read is done. If another
        // reload won during I/O we cannot establish which bytes are newer.
        let start = self.generation.load(Ordering::Relaxed);
        let loaded = self.read(changed, modules);
        // Only workers touch this lock. Keep a weak reference so the
        // watcher releases the source when the host consumes the edit.
        let mut pending = self.pending.lock().ok()?;
        if let Some(previous) = pending.upgrade()
            && previous.revision == start
            && let Some((module, path, source)) = &loaded
            && previous.module == *module
            && previous.path == *path
            && previous.source == *source
        {
            return Some(PreparedShell(previous));
        }
        let revision = start.wrapping_add(1);
        self.generation
            .compare_exchange(start, revision, Ordering::Relaxed, Ordering::Relaxed)
            .ok()?;
        let (module, path, source) = loaded?;
        let ready = Arc::new(Revision {
            generation: self.generation.clone(),
            revision,
            module,
            path,
            source,
        });
        *pending = Arc::downgrade(&ready);
        Some(PreparedShell(ready))
    }

    fn module_path(&self, name: &str) -> Option<PathBuf> {
        let root = self.roots.layers().next()?;
        if !root.is_absolute()
            || self.roots != Roots::new([root.to_owned()])
            || !valid_name(name)
            || scratch(name)
            || matches!(name, DEVTOOLS | DEVTOOLS_ACTIVITY)
        {
            return None;
        }
        let mods = root.join("mods");
        let dir = mods.join(name);
        let path = dir.join("main.luau");
        if !mods.symlink_metadata().ok()?.is_dir()
            || !dir.symlink_metadata().ok()?.is_dir()
            || self.roots.mod_candidates(name) != [path.as_path()]
        {
            return None;
        }
        Some(path)
    }

    fn read(&self, changed: &Path, modules: bool) -> Option<(Option<String>, PathBuf, String)> {
        if changed.file_name()? != "main.luau" {
            return None;
        }
        let shell = self.roots.file("main.luau")?;
        let (module, path) = if Self::matches(changed, &shell) {
            (None, shell)
        } else if modules {
            let name = changed.parent()?.file_name()?.to_str()?;
            let path = self.module_path(name)?;
            if !Self::matches(changed, &path) {
                return None;
            }
            (Some(name.to_owned()), path)
        } else {
            return None;
        };
        if !path.symlink_metadata().ok()?.is_file() {
            return None;
        }
        let mut source = String::new();
        File::open(&path)
            .ok()?
            .take(MAX_SOURCE as u64 + 1)
            .read_to_string(&mut source)
            .ok()?;
        (source.len() <= MAX_SOURCE).then_some((module, path, source))
    }

    fn matches(changed: &Path, path: &Path) -> bool {
        // macOS events can use /private under /tmp. Keep the logical
        // path for the editor and for source identity checks.
        changed == path
            || path
                .parent()
                .and_then(|dir| dir.canonicalize().ok())
                .is_some_and(|dir| changed == dir.join("main.luau"))
    }
}

impl Workspace {
    /// Create with the watcher. Replace it whenever app layers change.
    pub fn shell_loader(&self) -> ShellLoader {
        ShellLoader {
            roots: self.roots.clone(),
            languages: self.languages.clone(),
            capabilities: self.capabilities.clone(),
            previews: (self.components.len() >= 48).then(|| self.library.preview_cache()),
            pending: Arc::default(),
            generation: self.shell_generation.clone(),
        }
    }

    /// Use only for a burst touching the active shell alone. A broken edit
    /// follows the same last-good rollback and diagnostics path as a
    /// manual reload.
    pub fn apply_shell_reload(&mut self, prepared: PreparedShell) -> ShellReload {
        let PreparedShell(prepared) = prepared;
        if prepared.module.is_some()
            || !Arc::ptr_eq(&self.shell_generation, &prepared.generation)
            || self.shell.source() != Some(&prepared.path)
            || self.shell.module.is_none()
        {
            return ShellReload::Full;
        }
        if self.shell_generation.load(Ordering::Relaxed) != prepared.revision {
            return ShellReload::Superseded;
        }
        // Atomic replacement can generate several notifications for one
        // source. Re-running init could repeat effects it already sent.
        if self.shell.error().is_none()
            && self
                .shell
                .module
                .as_ref()
                .and_then(|module| module.capture_source.as_deref())
                == Some(prepared.source.as_str())
        {
            return ShellReload::Unchanged;
        }
        self.shell
            .load_source(SHELL, &prepared.source, Some(&prepared.path), &self.library);
        self.sync_menu_mods();
        self.settle();
        ShellReload::Applied
    }

    /// Apply an isolated mod edit to its base and every bound instance
    /// using the state at delivery. Full requires the regular loader.
    pub fn apply_module_reload(&mut self, prepared: PreparedShell) -> ShellReload {
        self.apply_module_reload_scoped(prepared).0
    }

    /// Also return the owners whose replacement passed its first view.
    /// Keep host resources for unchanged and rolled-back owners intact.
    pub fn apply_module_reload_scoped(
        &mut self,
        prepared: PreparedShell,
    ) -> (ShellReload, Vec<String>) {
        let PreparedShell(prepared) = prepared;
        let Some(name) = prepared.module.as_deref() else {
            return (ShellReload::Full, Vec::new());
        };
        if !Arc::ptr_eq(&self.shell_generation, &prepared.generation) {
            return (ShellReload::Full, Vec::new());
        }
        if self.shell_generation.load(Ordering::Relaxed) != prepared.revision {
            return (ShellReload::Superseded, Vec::new());
        }
        self.install_module(name, &prepared.path, &prepared.source, prepared.revision)
    }
}
