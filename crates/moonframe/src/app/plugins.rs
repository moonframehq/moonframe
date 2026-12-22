//! The Plugins window's place in the app: opening it, and laying the app
//! over again once a plugin came, went, or was turned on or off.

use super::*;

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

/// Lays every main window over `roots`, the layers read once the installed
/// packages changed. An installed app watches no files, so the Plugins
/// window says when they did.
pub(crate) fn packages_changed(roots: &Roots, cx: &mut App) {
    for app in hub::every(cx) {
        app.update(cx, |app, cx| {
            let base = app.layers.clone().unwrap_or_else(|| roots.clone());
            app.lay_over(base, cx);
        });
    }
}
