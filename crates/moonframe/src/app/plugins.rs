//! The Plugins window's place in the app: opening it, and laying the app
//! over again once a plugin came, went, or was turned on or off.

use {super::*, moonframe_core::ReadAhead, moonframe_providers::Discovery};

impl MoonframeApp {
    /// Opens the app's Plugins window, or raises it, whichever main window
    /// it was opened from.
    pub(crate) fn show_plugins(&mut self, cx: &mut Context<Self>) {
        self.show_plugins_in(packages::plugins::list_file(), cx);
    }

    /// [`Self::show_plugins`], on the plugins in `list` if one is named.
    pub(crate) fn show_plugins_in(&mut self, list: Option<PathBuf>, cx: &mut Context<Self>) {
        let (hub, folders) = (self.hub.clone(), self.folders.clone());
        // After this update, as for the component browser.
        windows::after_opening(cx, move |cx| {
            let open = (hub.read(cx).plugins).filter(|plugins| windows::is_open(*plugins, cx));
            match open {
                Some(plugins) => {
                    let _ = plugins.update(cx, |_, window, _| window.activate_window());
                },
                None => crate::plugins_window::PluginsWindow::open(
                    folders,
                    list,
                    move |plugins, cx| hub.update(cx, |hub, _| hub.plugins = plugins),
                    cx,
                ),
            }
        });
    }
}

/// What a window's new layers hold, read off the main thread.
pub(crate) struct Ahead {
    app: WeakEntity<MoonframeApp>,
    files: ReadAhead,
    /// With the first window only, as every window shares the providers.
    providers: Option<Discovery>,
}

/// Reads what every main window needs to be laid over `roots`, the layers
/// once the installed packages changed.
pub(crate) fn read_ahead(roots: &Roots, cx: &mut App) -> Task<Vec<Ahead>> {
    let mut readers = Vec::new();
    for app in hub::every(cx) {
        let this = app.read(cx);
        let hub = this.hub.read(cx);
        let roots = hub.entry_roots(this.layers.clone().unwrap_or_else(|| roots.clone()));
        let find = readers.is_empty().then(|| hub.finder(roots.clone()));
        readers.push((app.downgrade(), this.workspace.reader(roots), find));
    }
    cx.background_spawn(async move {
        readers
            .into_iter()
            .map(|(app, read, find)| Ahead {
                app,
                files: read(),
                providers: find.map(|find| find()),
            })
            .collect()
    })
}

/// Lays every main window over what was read for it. An installed app
/// watches no files, so the Plugins window says when its packages changed.
pub(crate) fn packages_changed(ahead: Vec<Ahead>, cx: &mut App) {
    for ahead in ahead {
        let _ = (ahead.app).update(cx, |app, cx| {
            app.lay_over_read(ahead.files, ahead.providers, cx);
        });
    }
}

impl MoonframeApp {
    /// [`Self::lay_over`], from files already read.
    fn lay_over_read(
        &mut self,
        files: ReadAhead,
        providers: Option<Discovery>,
        cx: &mut Context<Self>,
    ) {
        let roots = files.roots().clone();
        if &roots != self.workspace.roots() {
            self.lay(&roots, |workspace, _| workspace.set_roots_read(files), cx);
        }
        if let Some(found) = providers {
            self.reload_providers(|providers| providers.set_discovery(found), cx);
        }
    }
}
