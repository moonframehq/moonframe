//! Watching the app's folders, and reloading what changed.

use {
    crate::app::*,
    moonframe_core::{PreparedCatalogue, PreparedShell, ShellLoader, ShellReload},
    moonframe_providers::CAPABILITIES_FILE,
    std::sync::Mutex,
};

#[cfg(test)]
use {
    futures::channel::mpsc as trace,
    std::{sync::mpsc, time::Instant},
};

#[cfg(test)]
// First matching event, reload start and finish, last pre-reload frame, outcome.
type ReloadTrace = (Instant, Instant, Instant, u64, ShellReload);

#[cfg(test)]
struct Probe {
    path: PathBuf,
    observed: mpsc::Sender<PathBuf>,
    report: trace::UnboundedSender<ReloadTrace>,
}

#[derive(Clone, Copy)]
pub(super) enum ReloadScope<'a> {
    All,
    Shell,
    Owners(&'a [String]),
}

impl ReloadScope<'_> {
    pub(super) fn includes(self, owner: &str) -> bool {
        match self {
            Self::All => true,
            Self::Shell => owner == SHELL,
            Self::Owners(names) => names.iter().any(|name| name == owner),
        }
    }
}

#[derive(Default)]
enum Modules {
    #[default]
    Unchanged,
    Edit(PathBuf),
    Prepared(PreparedShell),
    All,
}

impl Modules {
    fn changed(loader: &ShellLoader, path: &Path, single_mod: bool) -> Self {
        if single_mod {
            Self::Edit(path.to_owned())
        } else {
            loader.prepare(path).map_or(Self::All, Self::Prepared)
        }
    }

    /// Only edits to the same file may replace a queued revision.
    fn merge(&mut self, newer: Self) {
        match (&*self, &newer) {
            (Self::All, _) | (_, Self::Unchanged) => {},
            (Self::Unchanged, _) => *self = newer,
            (Self::Edit(a), Self::Edit(b)) if a == b => {},
            (Self::Prepared(a), Self::Prepared(b)) if a.module_name() == b.module_name() => {
                *self = newer;
            },
            _ => *self = Self::All,
        }
    }

    // Reviewed writes move the original aside before publishing the replacement.
    // Read the final path once the burst settles, outside the queue lock.
    fn settle_edit(&mut self, loader: &ShellLoader) {
        if let Self::Edit(path) = self {
            *self = loader.prepare_edit(path).map_or(Self::All, Self::Prepared);
        }
    }
}

/// What a burst of file events touched.
#[derive(Default)]
struct Changes {
    modules: Modules,
    providers: bool,
    /// `packages.toml`: a package was installed, removed, or turned on or off.
    packages: bool,
    #[cfg(test)]
    observed: Option<Instant>,
}

impl Changes {
    fn empty(&self) -> bool {
        matches!(self.modules, Modules::Unchanged) && !self.packages && !self.providers
    }

    fn merge(&mut self, newer: Self) {
        self.modules.merge(newer.modules);
        self.providers |= newer.providers;
        self.packages |= newer.packages;
        #[cfg(test)]
        if self.observed.is_none() {
            self.observed = newer.observed;
        }
    }
}

/// Watches every layer, and the list of packages in the window's own
/// folder. Other profiles, inside the user's folder, are none of its
/// business.
/// Watches the app's folders for changes to load, unless it is a bundle
/// out of Developer Mode: what ships does not change under its users, and
/// nothing they or another process write there reloads or restarts it.
pub(super) fn watching(
    workspace: &Workspace,
    folders: &Folders,
    cx: &mut Context<MoonframeApp>,
) -> Watching {
    if !watches(workspace) {
        return Watching::default();
    }
    let made = watch(
        workspace,
        folders,
        false,
        cx,
        #[cfg(test)]
        None,
    );
    let starting = cx.spawn(async move |this, cx| {
        let started = cx.background_spawn(async move { start(made?) }).await;
        let _ = this.update(cx, |this, _| match started {
            Ok(watcher) => this._watcher.watcher = Some(watcher),
            Err(error) => {
                this._watcher = Watching::default();
                tracing::warn!("not watching for changes: {error}");
            },
        });
    });
    Watching {
        watcher: None,
        _starting: Some(starting),
    }
}

/// Whether the app `workspace` holds is watched.
pub(super) fn watches(workspace: &Workspace) -> bool {
    // Deterministic tests opt into OS events separately, after allowing
    // the GPUI scheduler to park for cross-thread wakes.
    !cfg!(test)
        // Sealed: what it was exported with is all it ever shows.
        && !crate::player::running()
        && !(paths::in_bundle()
            && crate::release()
            && workspace.roots().external_entries().is_empty())
}

/// The watcher of the app's folders.
#[derive(Default)]
pub(super) struct Watching {
    watcher: Option<RecommendedWatcher>,
    /// Asking the system for the events, which waits for it, on another
    /// thread; one watcher after this one ends it.
    _starting: Option<Task<()>>,
}

impl Watching {
    pub(super) fn on(&self) -> bool {
        self.watcher.is_some() || self._starting.is_some()
    }
}

/// A watcher and the folders it is still to be told of.
type Made = (RecommendedWatcher, Vec<PathBuf>);

fn start((mut watcher, folders): Made) -> notify::Result<RecommendedWatcher> {
    for folder in folders {
        watcher.watch(&folder, RecursiveMode::Recursive)?;
    }
    Ok(watcher)
}

impl MoonframeApp {
    /// Opt into real OS events only in tests that allow GPUI to park.
    #[cfg(all(test, unix, feature = "markdown", feature = "studio"))]
    pub(crate) fn watch_source_reload(
        &mut self,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> notify::Result<(
        mpsc::Receiver<PathBuf>,
        trace::UnboundedReceiver<ReloadTrace>,
    )> {
        self.watch_edit(path, false, cx)
    }

    #[cfg(all(test, unix, feature = "markdown", feature = "studio"))]
    pub(crate) fn watch_edit(
        &mut self,
        path: PathBuf,
        single_mod: bool,
        cx: &mut Context<Self>,
    ) -> notify::Result<(
        mpsc::Receiver<PathBuf>,
        trace::UnboundedReceiver<ReloadTrace>,
    )> {
        let (observed, events) = mpsc::channel();
        let (report, reloads) = trace::unbounded();
        let made = watch(
            &self.workspace,
            &self.folders,
            single_mod,
            cx,
            Some(Probe {
                path,
                observed,
                report,
            }),
        )?;
        self._watcher.watcher = Some(start(made)?);
        Ok((events, reloads))
    }

    /// Hears no more OS events. A burst already queued still reloads once
    /// the clock passes `SETTLE`.
    #[cfg(all(
        test,
        feature = "messaging",
        feature = "studio",
        any(target_os = "macos", target_os = "linux")
    ))]
    pub(crate) fn stop_watching(&mut self) {
        self._watcher = Watching::default();
    }

    /// Watches again: the folders or Developer Mode changed.
    pub(super) fn rewatch(&mut self, cx: &mut Context<Self>) {
        // The one before hears events until this one does.
        let before = self._watcher.watcher.take();
        self._watcher = watching(&self.workspace, &self.folders, cx);
        if self._watcher._starting.is_some() {
            self._watcher.watcher = before;
        }
    }

    /// Manual reloads always reread the entire app.
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        self.reload_all(None, cx);
    }

    fn reload_all(&mut self, catalogue: Option<PreparedCatalogue>, cx: &mut Context<Self>) {
        crate::render::images::forget();
        #[cfg(all(feature = "video", target_os = "macos"))]
        crate::video::now_playing::close(self.main_window, cx);
        if let Some(prepared) = catalogue {
            self.workspace.reload_with_catalogue(prepared);
        } else {
            self.workspace.reload();
        }
        self.recheck_source_files();
        crate::assets::reload_app_folders(self.workspace.roots().clone(), cx);
        self.finish_reload(ReloadScope::All, cx);
    }

    fn finish_reload(&mut self, scope: ReloadScope<'_>, cx: &mut Context<Self>) {
        #[cfg(all(feature = "replay", target_os = "macos"))]
        crate::replay::reloaded();
        self.forward_requests("reload", Some(scope), cx);
        #[cfg(any(feature = "acp", feature = "chat"))]
        self.sweep_agents();
        let before = std::mem::replace(&mut self.asked, self.workspace.chrome());
        if self.asked != before && self.asked != self.chrome {
            tracing::warn!(
                "main.luau asks for {:?}; the window keeps {:?} until the app restarts",
                self.asked,
                self.chrome
            );
            self.show_toast("The window's title bar changes when the app restarts", cx);
        }
        bind_menu_keys(self.workspace.menus(), cx);
        crate::host_menus::install_for(&self.workspace, cx);
        if matches!(scope, ReloadScope::All) {
            self.apply_theme(cx);
        }
        report(&self.workspace);
        self.live.reloaded(self._watcher.on());
        cx.notify();
    }
}

// A conditional write stages its old and new bytes next to the mod.
// FSEvents also reports that directory itself. Its existence cannot
// change mod resolution. Continue processing every other path in the event.
fn reviewed_staging_dir(path: &Path) -> bool {
    path.parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .is_some_and(|name| name == "mods")
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix('.')?.strip_suffix(".devtools"))
            .is_some_and(|id| id.len() == 16 && id.bytes().all(|c| c.is_ascii_hexdigit()))
}

/// Whether `path` is a folder with something in it. One moved in brings its
/// files without an event for each; one just made has none yet, and each
/// will have its own. An app makes such folders as it runs (Simple, one for
/// the next chat's window at every launch), which must reload nothing.
fn holds_files(path: &Path) -> bool {
    std::fs::read_dir(path).is_ok_and(|entries| {
        entries.flatten().any(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => holds_files(&entry.path()),
            _ => true,
        })
    })
}

fn watch(
    workspace: &Workspace,
    folders: &Folders,
    single_mod: bool,
    cx: &mut Context<MoonframeApp>,
    #[cfg(test)] probe: Option<Probe>,
) -> notify::Result<Made> {
    #[cfg(test)]
    let report = probe.as_ref().map(|probe| probe.report.clone());
    let loader = Arc::new(workspace.shell_loader());
    let shells = loader.clone();
    // One wake per burst and one pending source even if the window is busy.
    // Only the watcher and a background task ever lock the pending changes.
    let pending = Arc::new(Mutex::new(Changes::default()));
    let incoming = pending.clone();
    let (sender, mut changes) = futures::channel::mpsc::unbounded();
    // Events name absolute, resolved paths; compare against the same.
    let layers: Vec<PathBuf> = workspace
        .roots()
        .layers()
        .filter(|_| !(paths::in_bundle() && crate::release()))
        .chain(
            workspace
                .roots()
                .external_entries()
                .values()
                .map(|entry| entry.path.as_path()),
        )
        .filter(|layer| layer.is_dir())
        .map(Path::to_owned)
        .collect();
    let resolved = |folder: &Path| folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
    let own = folders.own().map(|own| resolved(&own));
    let folders = folders.clone();
    // The packages, what the user allowed each, and which of the app's
    // components they may replace. An event names them as watched, which may
    // be through a link.
    let lists: Vec<PathBuf> = folders
        .own()
        .into_iter()
        .chain(own.clone())
        .flat_map(|own| {
            [packages::FILE, packages::REPLACES_FILE, CAPABILITIES_FILE].map(|file| own.join(file))
        })
        .collect();
    let others = folders
        .user
        .as_deref()
        .map(|user| resolved(&paths::profiles_folder(user)));
    let providers: Vec<PathBuf> = layers
        .iter()
        .map(|layer| {
            layer
                .canonicalize()
                .unwrap_or_else(|_| layer.clone())
                .join("providers")
        })
        .chain(
            workspace
                .roots()
                .external_entries()
                .values()
                .map(|entry| resolved(&entry.provider_dir())),
        )
        .collect();
    let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else {
            return;
        };
        if event.kind.is_access() {
            return;
        }
        let mut found = Changes::default();
        for path in &event.paths {
            if others
                .as_ref()
                .is_some_and(|others| path.starts_with(others))
                && !own.as_ref().is_some_and(|own| path.starts_with(own))
            {
                continue;
            }
            // Git writes its own files as a package is fetched; the
            // checkout it makes is what counts.
            if path.components().any(|part| part.as_os_str() == ".git") {
                continue;
            }
            // A package's manifest says what it asks for.
            if lists.contains(path)
                || path
                    .file_name()
                    .is_some_and(|name| name == packages::MANIFEST)
            {
                found.packages = true;
            } else if providers
                .iter()
                .any(|providers| path.starts_with(providers))
            {
                // Builds write their lock and output; those must not loop
                // back into a rebuild.
                let built = path.components().any(|part| part.as_os_str() == "target")
                    || path.file_name().is_some_and(|name| name == "Cargo.lock");
                found.providers |= !built && !path.is_dir();
            } else {
                #[cfg(test)]
                if probe.as_ref().is_some_and(|probe| path == &probe.path) {
                    found.observed = Some(Instant::now());
                }
                // `.ftl`: the app's words, which modules read on load;
                // `.svg`: its own icons (`icons/app-NAME.svg`), read then too.
                if path.extension().is_some_and(|extension| {
                    ["luau", "ftl", "svg"].iter().any(|kind| extension == *kind)
                }) || (holds_files(path) && !(single_mod && reviewed_staging_dir(path)))
                {
                    found
                        .modules
                        .merge(Modules::changed(&shells, path, single_mod));
                }
            }
        }
        if !found.empty() {
            let mut pending = incoming.lock().unwrap_or_else(|e| e.into_inner());
            let wake = pending.empty();
            pending.merge(found);
            drop(pending);
            if wake {
                let _ = sender.unbounded_send(());
            }
            #[cfg(test)]
            if let Some(probe) = &probe {
                for path in event.paths {
                    let _ = probe.observed.send(path);
                }
            }
        }
    })?;
    // Packages are cloned inside the user's folder, already watched.
    let nested = |layer: &Path| {
        let mut outers = layers.iter();
        outers.any(|outer| layer.starts_with(outer) && layer != outer)
    };
    let watched = layers.iter().filter(|layer| !nested(layer)).cloned();
    let watched = watched.collect();
    cx.spawn(async move |this, cx| {
        while changes.next().await.is_some() {
            let pending = pending.clone();
            let loader = loader.clone();
            let settle = cx.background_executor().timer(SETTLE);
            let (burst, catalogue) = cx
                .background_executor()
                .spawn(async move {
                    settle.await;
                    let mut burst =
                        std::mem::take(&mut *pending.lock().unwrap_or_else(|e| e.into_inner()));
                    burst.modules.settle_edit(&loader);
                    let catalogue = if matches!(burst.modules, Modules::All) && !burst.packages {
                        loader.prepare_catalogue()
                    } else {
                        None
                    };
                    (burst, catalogue)
                })
                .await;
            if burst.packages {
                // Kept before it shows, so it can be undone.
                let before = this.update(cx, |this, cx| {
                    this.snapshot("changed", cx);
                    this.workspace.roots().clone()
                });
                let Ok(before) = before else {
                    break;
                };
                plugins::packages_changed(folders.clone(), false, cx).await;
                // Laid over again, everything in it was loaded.
                match this.read_with(cx, |this, _| this.workspace.roots() != &before) {
                    Ok(true) => continue,
                    Ok(false) => {},
                    Err(_) => break,
                }
            }
            let reloaded = this.update(cx, |this, cx| {
                if !burst.packages {
                    this.snapshot("changed", cx);
                }
                if !matches!(burst.modules, Modules::Unchanged) {
                    #[cfg(test)]
                    let (start, frame) = (Instant::now(), this.inspector.frame());
                    let mut scope = ReloadScope::Shell;
                    let owners;
                    let outcome = match burst.modules {
                        Modules::Prepared(prepared) if !burst.providers && !burst.packages => {
                            if prepared.module_name().is_some() {
                                let result;
                                (result, owners) =
                                    this.workspace.apply_module_reload_scoped(prepared);
                                scope = ReloadScope::Owners(&owners);
                                result
                            } else {
                                this.workspace.apply_shell_reload(prepared)
                            }
                        },
                        _ => ShellReload::Full,
                    };
                    // A successor may have arrived after the burst was taken.
                    // It could target a different mod, so neither edit may be lost.
                    let outcome = if single_mod && outcome == ShellReload::Superseded {
                        ShellReload::Full
                    } else {
                        outcome
                    };
                    match outcome {
                        ShellReload::Full => this.reload_all(catalogue, cx),
                        ShellReload::Applied => {
                            this.recheck_source_files();
                            this.finish_reload(scope, cx);
                        },
                        // No init ran, so don't sweep claims or schedule a draw.
                        ShellReload::Unchanged | ShellReload::Superseded => {},
                    }
                    #[cfg(test)]
                    if let (Some(send), Some(event)) = (&report, burst.observed) {
                        let _ = send.unbounded_send((event, start, Instant::now(), frame, outcome));
                    }
                }
                if burst.providers {
                    this.reload_providers(Providers::reload, cx);
                }
            });
            if reloaded.is_err() {
                break;
            }
        }
    })
    .detach();
    Ok((watcher, watched))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {crate::app::watch::Modules, moonframe_core::Workspace, std::fs};

    #[test]
    fn an_empty_folder_is_no_change() {
        let dir = tempfile::tempdir().unwrap();
        let made = dir.path().join("window-1");
        assert!(!super::holds_files(&made), "one gone");
        fs::create_dir_all(made.join("parts")).unwrap();
        assert!(!super::holds_files(&made));
        fs::write(made.join("parts/a.luau"), "").unwrap();
        assert!(super::holds_files(&made));
    }

    #[test]
    fn only_private_staging_directories_inside_mods_are_ignored() {
        let staging = crate::app::watch::reviewed_staging_dir;
        assert!(staging("mods/example/.0123456789abcdef.devtools".as_ref()));
        for path in [
            "mods/example",
            "mods/example/.user.devtools",
            "mods/example/.0123456789abcdef.devtools/main.luau",
            "mods/.0123456789abcdef.devtools",
        ] {
            assert!(!staging(path.as_ref()));
        }
    }

    #[test]
    fn reviewed_move_aside_reads_the_replacement_after_the_burst() {
        let root = tempfile::tempdir().unwrap();
        let shell = root.path().join("main.luau");
        let folder = root.path().join("mods/example");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("main.luau");
        fs::write(
            &shell,
            "return mod {view=function() return ui.mount 'example' end}",
        )
        .unwrap();
        fs::write(
            &path,
            "return mod {view=function() return ui.text 'before' end}",
        )
        .unwrap();
        let mut ws = Workspace::open(root.path(), false);
        let loader = ws.shell_loader();
        fs::rename(&path, folder.join("previous")).unwrap();
        let changed = |path| Modules::changed(&loader, path, true);
        let mut pending = changed(&path);
        fs::write(
            &path,
            "return mod {view=function() return ui.text 'after' end}",
        )
        .unwrap();
        pending.merge(changed(&path));
        pending.settle_edit(&loader);
        let Modules::Prepared(edit) = pending else {
            panic!("the replacement should be a single mod edit");
        };
        assert_eq!(
            ws.apply_module_reload(edit),
            moonframe_core::ShellReload::Applied
        );

        let mut mixed = changed(&path);
        mixed.merge(changed(&shell));
        mixed.merge(changed(&path));
        mixed.settle_edit(&loader);
        assert!(matches!(mixed, Modules::All));

        fs::remove_file(&path).unwrap();
        let mut deleted = changed(&path);
        deleted.settle_edit(&loader);
        assert!(matches!(deleted, Modules::All));
    }

    #[test]
    fn only_edits_to_the_same_destination_can_replace_each_other() {
        let root = tempfile::tempdir().unwrap();
        let shell = root.path().join("main.luau");
        fs::write(
            &shell,
            "return mod {view=function() return ui.mount 'left' end}",
        )
        .unwrap();
        let paths = ["left", "right"].map(|name| {
            let folder = root.path().join("mods").join(name);
            fs::create_dir_all(&folder).unwrap();
            let path = folder.join("main.luau");
            fs::write(
                &path,
                "return mod {view=function() return ui.text 'hello' end}",
            )
            .unwrap();
            path
        });
        let ws = Workspace::open(root.path(), false);
        let loader = ws.shell_loader();
        let edit = |path| Modules::Prepared(loader.prepare_edit(path).unwrap());
        for other in [&shell, &paths[1]] {
            let mut pending = edit(&paths[0]);
            pending.merge(edit(&paths[0]));
            assert!(matches!(pending, Modules::Prepared(_)));
            pending.merge(edit(other));
            pending.merge(edit(&paths[0]));
            assert!(matches!(pending, Modules::All));
        }
    }
}
