//! Live reload. A shell edit can reuse the other mods and component library.
//! Provider changes restart their providers independently.

use {
    crate::Ui,
    moonframe_core::{PreparedCatalogue, PreparedShell, ShellLoader, ShellReload},
    notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher, recommended_watcher},
    rune::Waker,
    std::{
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex, PoisonError, TryLockError,
            atomic::{AtomicBool, Ordering},
        },
    },
};

/// What a mod's look, behaviour and words come from, and the app's icons.
const WATCHED: &[&str] = &["luau", "toml", "ftl", "svg"];

enum Reload {
    Prepared(PreparedShell),
    Preparing,
    Catalogue(PreparedCatalogue),
    Full,
}

impl Reload {
    // A reviewed save moves main.luau aside before publishing its replacement.
    // The move can race the read itself. Retry a failed preparation once on
    // the notify thread before a full reload becomes sticky for this burst.
    fn edit(loader: &ShellLoader, path: &Path, settle: impl FnOnce()) -> Self {
        if let Some(edit) = loader.prepare_edit(path) {
            return Self::Prepared(edit);
        }
        if !path.ends_with("main.luau") {
            return Self::Full;
        }
        settle();
        loader.prepare_edit(path).map_or(Self::Full, Self::Prepared)
    }
}

/// Keep just the newest prepared edit to one destination. Full reload
/// covers different destinations in the same burst.
#[derive(Default)]
struct Modules {
    single_mod: bool,
    ready: AtomicBool,
    pending: Mutex<Option<Reload>>,
}

impl Modules {
    #[cfg(test)]
    fn queue(&self, reload: Reload) {
        self.enqueue(reload, false);
    }

    // A full reload rereads all inputs at delivery, including edits received
    // during preparation. Never start a second worker for the same burst.
    fn enqueue(&self, reload: Reload, prepare: bool) -> bool {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        match (&*pending, &reload) {
            (Some(Reload::Preparing), _) => return false,
            (Some(Reload::Full | Reload::Catalogue(_)), _) => {},
            (Some(Reload::Prepared(a)), Reload::Prepared(b))
                if a.module_name() != b.module_name() =>
            {
                *pending = Some(Reload::Full);
            },
            _ => *pending = Some(reload),
        }
        let start = prepare && matches!(*pending, Some(Reload::Full));
        if start {
            *pending = Some(Reload::Preparing);
        }
        self.ready.store(!start, Ordering::Release);
        start
    }

    fn publish(&self, result: Option<PreparedCatalogue>) {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        *pending = Some(result.map_or(Reload::Full, Reload::Catalogue));
        self.ready.store(true, Ordering::Release);
    }

    fn take(&self) -> Option<Reload> {
        if !self.ready.load(Ordering::Acquire) {
            return None;
        }
        let mut pending = match self.pending.try_lock() {
            Ok(slot) => slot,
            // The writer wakes the window after releasing the slot.
            Err(TryLockError::WouldBlock) => return None,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
        };
        // A full burst can replace an already ready edit before the lock.
        if matches!(*pending, Some(Reload::Preparing)) {
            return None;
        }
        self.ready.store(false, Ordering::Release);
        pending.take()
    }
}

pub(crate) struct Watching {
    _watcher: RecommendedWatcher,
    modules: Arc<Modules>,
    /// Something in a provider's folder changed: find the providers again
    /// and restart those whose folder changed.
    providers: Arc<AtomicBool>,
}

#[cfg(all(test, not(feature = "sealed")))]
impl Watching {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) fn catalogue_pending(&self) -> bool {
        self.modules
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|item| matches!(item, Reload::Catalogue(_)))
    }

    pub(crate) fn full_pending(&self) -> bool {
        self.modules
            .pending
            .try_lock()
            .is_ok_and(|pending| matches!(*pending, Some(Reload::Full | Reload::Catalogue(_))))
    }

    /// Whether the next reload shows `source`. An event from before the edit
    /// may have queued the code it replaced.
    pub(crate) fn source_pending(&self, source: &str) -> bool {
        self.full_pending()
            || self.modules.pending.try_lock().is_ok_and(|pending| {
                matches!(&*pending, Some(Reload::Prepared(edit)) if edit.source() == source)
            })
    }

    /// Stops listening, and returns once no callback or worker is left. What
    /// is queued stays. A duplicate event holding the queue as a frame draws
    /// puts the reload off to the next wake, so a test of one frame stops
    /// the watcher first.
    pub(crate) fn stop(&mut self) {
        let Ok(idle) = recommended_watcher(|_: notify::Result<notify::Event>| {}) else {
            panic!("no idle watcher to put in its place");
        };
        self._watcher = idle;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while Arc::strong_count(&self.modules) > 1 {
            assert!(
                std::time::Instant::now() < deadline,
                "the watcher did not stop"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

/// Watches every layer of `ui`'s app; `None`, with a warning, if it can't.
pub(crate) fn watching(ui: &Ui, wake: Waker) -> Option<Watching> {
    watch_edits(ui, wake, false)
}

pub(crate) fn watch_edits(ui: &Ui, wake: Waker, single_mod: bool) -> Option<Watching> {
    let loader = ui.workspace().shell_loader();
    let modules = Arc::new(Modules {
        single_mod,
        ..Modules::default()
    });
    let providers = Arc::new(AtomicBool::new(false));
    let (told_modules, told_providers) = (Arc::clone(&modules), Arc::clone(&providers));
    let layers: Vec<PathBuf> = ui
        .workspace()
        .roots()
        .layers()
        .map(Path::to_owned)
        .collect();
    // Events name absolute, resolved paths; compare against the same.
    let provider_dirs: Vec<PathBuf> = layers
        .iter()
        .map(|layer| {
            layer
                .canonicalize()
                .unwrap_or_else(|_| layer.clone())
                .join("providers")
        })
        .collect();
    let mut watcher = recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else {
            return;
        };
        if !matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
        ) {
            return;
        }
        let mut module = None;
        let (mut mixed, mut provider) = (false, false);
        for path in &event.paths {
            match changed(path, &provider_dirs) {
                Some(Changed::Module) => {
                    mixed |= module.replace(path).is_some_and(|other| other != path);
                },
                Some(Changed::Provider) => provider = true,
                None => {},
            }
        }
        if let Some(path) = module {
            let reload = if mixed {
                Reload::Full
            } else if single_mod {
                Reload::edit(&loader, path, || {
                    replaced(path, || {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    });
                })
            } else {
                loader.prepare(path).map_or(Reload::Full, Reload::Prepared)
            };
            if told_modules.enqueue(reload, loader.has_large_catalogue()) {
                let modules = told_modules.clone();
                let source = loader.clone();
                let notify = wake.clone();
                if std::thread::Builder::new()
                    .spawn(move || {
                        // A worker failure must not leave the queue in Preparing.
                        let prepared = std::panic::catch_unwind(|| source.prepare_catalogue())
                            .unwrap_or_default();
                        modules.publish(prepared);
                        notify();
                    })
                    .is_err()
                {
                    told_modules.publish(None);
                }
            }
        }
        if provider {
            told_providers.store(true, Ordering::Release);
        }
        if provider || (module.is_some() && told_modules.ready.load(Ordering::Acquire)) {
            wake();
        }
    })
    .inspect_err(|error| tracing::warn!("not watching for changes: {error}"))
    .ok()?;
    for layer in &layers {
        if let Err(error) = watcher.watch(layer, RecursiveMode::Recursive) {
            tracing::warn!("not watching {}: {error}", layer.display());
        }
    }
    Some(Watching {
        _watcher: watcher,
        modules,
        providers,
    })
}

/// Waits for a reviewed save to put its file back at `path`. How long the
/// name stays absent is up to the machine: a busy one takes well over 20 ms.
/// Gives up after 25 waits of `pause`, half a second, when the file was
/// deleted instead.
fn replaced(path: &Path, mut pause: impl FnMut()) {
    for _ in 0..25 {
        pause();
        if path.exists() {
            return;
        }
    }
}

/// What a change at `path` touched.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Changed {
    Module,
    Provider,
}

/// What a change at `path` touches, as GPUI's watcher sorts it: anything
/// in a layer's `providers/` but its builds (`target/`, `Cargo.lock`, which
/// would loop back into a rebuild), else a mod's file. Git's own files, as
/// a package is fetched, are neither.
pub(crate) fn changed(path: &Path, provider_dirs: &[PathBuf]) -> Option<Changed> {
    if path.components().any(|part| part.as_os_str() == ".git") {
        return None;
    }
    if provider_dirs.iter().any(|dir| path.starts_with(dir)) {
        let built = path.components().any(|part| part.as_os_str() == "target")
            || path.file_name().is_some_and(|name| name == "Cargo.lock");
        return (!built && !path.is_dir()).then_some(Changed::Provider);
    }
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| WATCHED.contains(&extension))
        .then_some(Changed::Module)
}

impl Ui {
    fn reload_modules(&self, modules: &Modules) -> bool {
        let Some(reload) = modules.take() else {
            return false;
        };
        // The watcher can report the same write several times. Only mark
        // the workspace touched after a load, so duplicates wake no siblings.
        let mut workspace = self.shared.workspace_mut();
        // Keep user requests apart from what init may ask again.
        self.shared
            .before_load
            .borrow_mut()
            .extend(workspace.take_requests());
        let mut catalogue = None;
        let mut apply = |reload| match reload {
            Reload::Catalogue(prepared) => {
                catalogue = Some(prepared);
                ShellReload::Full
            },
            Reload::Preparing => ShellReload::Unchanged,
            Reload::Prepared(prepared) if prepared.module_name().is_some() => {
                workspace.apply_module_reload(prepared)
            },
            Reload::Prepared(prepared) => workspace.apply_shell_reload(prepared),
            Reload::Full => ShellReload::Full,
        };
        let mut result = apply(reload);
        // A different destination may have superseded an edit already
        // taken out of the queue. A full reload covers both in that case.
        if modules.single_mod && result == ShellReload::Superseded {
            result = ShellReload::Full;
        }
        // The watcher may have replaced the snapshot between take and
        // apply. Give an already queued successor this frame, at most once.
        if result == ShellReload::Superseded
            && let Some(next) = modules.take()
        {
            result = apply(next);
        }
        match result {
            ShellReload::Unchanged | ShellReload::Superseded => return false,
            ShellReload::Full => {
                if let Some(prepared) = catalogue {
                    workspace.reload_with_catalogue(prepared);
                } else {
                    workspace.reload();
                }
                crate::icons::reload_app_folders(workspace.roots().clone(), self.icon_wakers());
            },
            ShellReload::Applied => {},
        }
        crate::briefs::sync(&workspace);
        self.touched.set(true);
        self.shared.loaded.set(true);
        true
    }

    /// Applies a prepared shell or reloads all modules, then handles any
    /// provider changes. Returns whether the window should draw again.
    pub(crate) fn reload_changed(&mut self) -> bool {
        let Some(watching) = &self.watching else {
            return false;
        };
        let changed = self.reload_modules(&watching.modules);
        let providers = watching.providers.swap(false, Ordering::AcqRel);
        if providers && let Some(running) = &mut self.providers {
            let before: Vec<String> = running.names().map(str::to_owned).collect();
            running.reload();
            let gone: Vec<String> = before
                .into_iter()
                .filter(|name| !running.names().any(|now| now == name.as_str()))
                .collect();
            // Every state of a provider whose folder is gone, one that never
            // ran (a wrong manifest) too.
            let found: Vec<String> = running.discovered().map(str::to_owned).collect();
            let before = self.run_states.len();
            self.run_states.retain(|name, _| found.contains(name));
            let forgot = self.run_states.len() != before;
            let states = moonframe_core::Data::Map(self.run_states.clone());
            let mut workspace = self.workspace_mut();
            for name in &gone {
                workspace.clear_host(name, None);
            }
            if forgot {
                workspace.set_host("providers", states);
            }
        }
        changed || providers
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            Ui,
            watch::{Modules, Reload, replaced},
        },
        moonframe_core::{SHELL, ShellReload, Workspace},
        std::fs,
    };

    #[test]
    fn move_aside_then_publish_keeps_the_edit_local_but_deletion_reloads_all() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("mods/left");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            dir.path().join("main.luau"),
            "return mod {view=function() return ui.mount 'left' end}",
        )
        .unwrap();
        let path = folder.join("main.luau");
        fs::write(
            &path,
            "return mod {view=function() return ui.text 'before' end}",
        )
        .unwrap();
        let mut workspace = Workspace::open(dir.path(), false);
        let loader = workspace.shell_loader();
        let staged = folder.join("approved");
        fs::write(
            &staged,
            "return mod {view=function() return ui.text 'after' end}",
        )
        .unwrap();
        fs::rename(&path, folder.join("previous")).unwrap();
        let Reload::Prepared(edit) =
            Reload::edit(&loader, &path, || fs::rename(staged, &path).unwrap())
        else {
            panic!("replacement should be a local edit");
        };
        assert_eq!(edit.module_name(), Some("left"));
        assert_eq!(workspace.apply_module_reload(edit), ShellReload::Applied);
        // A rename can also race a read after the entry was found. Force
        // the read to fail while the path exists, then restore valid source.
        let restored = "return mod {view=function() return ui.text 'restored' end}";
        fs::write(&path, [0xff]).unwrap();
        let Reload::Prepared(edit) =
            Reload::edit(&loader, &path, || fs::write(&path, restored).unwrap())
        else {
            panic!("the replacement after a failed read should stay local");
        };
        assert_eq!(edit.source(), restored);
        assert_eq!(workspace.apply_module_reload(edit), ShellReload::Applied);
        fs::write(&path, [0xff]).unwrap();
        assert!(matches!(Reload::edit(&loader, &path, || {}), Reload::Full));

        fs::remove_file(&path).unwrap();
        assert!(matches!(Reload::edit(&loader, &path, || {}), Reload::Full));
    }

    #[test]
    fn a_reviewed_save_is_waited_for_past_the_first_look() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.luau");
        let source = "return mod {view=function() return ui.text 'after' end}";
        fs::write(
            &path,
            "return mod {view=function() return ui.text 'before' end}",
        )
        .unwrap();
        let workspace = Workspace::open(dir.path(), false);
        let loader = workspace.shell_loader();
        fs::remove_file(&path).unwrap();
        let mut waits = 0;
        let reload = Reload::edit(&loader, &path, || {
            replaced(&path, || {
                waits += 1;
                if waits == 3 {
                    fs::write(&path, source).unwrap();
                }
            });
        });
        let Reload::Prepared(edit) = reload else {
            panic!("a late replacement should stay a local edit");
        };
        assert_eq!(edit.source(), source);
        assert_eq!(waits, 3);

        // Deleted for good: it gives up.
        fs::remove_file(&path).unwrap();
        let mut waits = 0;
        replaced(&path, || waits += 1);
        assert!(waits > 3);
    }

    #[test]
    fn duplicate_and_superseded_shell_wakes_leave_siblings_asleep() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.luau");
        fs::write(
            &path,
            "return mod {view=function() return ui.text 'original' end}",
        )
        .unwrap();
        let ui = Ui::open(dir.path().to_owned(), None);
        let loader = ui.workspace().shell_loader();
        let modules = Modules::default();
        modules.queue(Reload::Prepared(loader.prepare(&path).unwrap()));
        assert!(!ui.reload_modules(&modules));
        assert!(!ui.touched.get());

        fs::write(
            &path,
            "return mod {view=function() return ui.text 'next' end}",
        )
        .unwrap();
        modules.queue(Reload::Prepared(loader.prepare(&path).unwrap()));
        ui.shared.workspace_mut().reload();
        assert!(!ui.reload_modules(&modules));
        assert!(!ui.touched.get());
    }

    #[test]
    fn mixed_destinations_require_full_reload_even_if_the_next_edit_is_a_duplicate() {
        let dir = tempfile::tempdir().unwrap();
        let shell = dir.path().join("main.luau");
        fs::write(
            &shell,
            "return mod { view=function() return ui.mount 'left' end }",
        )
        .unwrap();
        let files = ["left", "right"].map(|name| {
            let folder = dir.path().join("mods").join(name);
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join("main.luau");
            fs::write(
                &path,
                "return mod {view=function() return ui.text 'hello' end}",
            )
            .unwrap();
            path
        });
        let ws = Workspace::open(dir.path(), false);
        let loader = ws.shell_loader();
        let modules = Modules::default();
        let queue = |path| modules.queue(Reload::Prepared(loader.prepare_edit(path).unwrap()));
        queue(&files[0]);
        queue(&files[0]);
        assert!(matches!(modules.take(), Some(Reload::Prepared(_))));
        for other in [&shell, &files[1]] {
            queue(&files[0]);
            queue(other);
            queue(&files[0]);
            assert!(matches!(modules.take(), Some(Reload::Full)));
        }
    }

    #[test]
    fn one_background_pass_covers_edits_during_a_full_reload() {
        let modules = Modules::default();
        assert!(modules.enqueue(Reload::Full, true));
        assert!(!modules.enqueue(Reload::Full, true));
        assert!(modules.take().is_none());
        modules.publish(None);
        assert!(matches!(modules.take(), Some(Reload::Full)));
        assert!(modules.take().is_none());
    }

    #[test]
    fn newest_shell_wins_but_a_full_reload_cannot_be_downgraded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.luau");
        let write = |version| {
            let source = format!(
                r#"
                return mod {{
                    init = function() return {version} end,
                    view = function() return ui.text 'shell' end,
                }}
            "#
            );
            fs::write(&path, source).unwrap();
        };
        write(1);
        let mut workspace = Workspace::open(dir.path().to_owned(), true);
        let loader = workspace.shell_loader();
        let modules = Modules::default();
        let enqueue = |version| {
            write(version);
            modules.queue(Reload::Prepared(loader.prepare(&path).unwrap()));
        };
        enqueue(2);
        enqueue(3);
        let Some(Reload::Prepared(prepared)) = modules.take() else {
            panic!("expected a single shell update");
        };
        assert!(matches!(
            workspace.apply_shell_reload(prepared),
            ShellReload::Applied
        ));
        let current = workspace.slot(SHELL).unwrap().state().unwrap().unwrap();
        assert_eq!(current.as_i64(), Some(3));
        assert!(modules.take().is_none());

        enqueue(4);
        modules.queue(Reload::Full);
        enqueue(5);
        let writer = modules.pending.lock().unwrap();
        assert!(modules.take().is_none());
        drop(writer);
        assert!(matches!(modules.take(), Some(Reload::Full)));
        assert!(modules.take().is_none());
    }
}
