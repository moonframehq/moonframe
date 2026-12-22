//! The Plugins window's place in the app: opening it, and laying the app
//! over again once a plugin came, went, or was turned on or off.

use super::*;

impl MoonframeApp {
    /// Opens the Plugins window, or raises it.
    pub(crate) fn show_plugins(&mut self, cx: &mut Context<Self>) {
        // After this update, as for the component browser.
        let app = cx.entity();
        windows::after_opening(cx, move |cx| {
            let open = (app.read(cx).plugins).filter(|plugins| windows::is_open(*plugins, cx));
            match open {
                Some(plugins) => {
                    let _ = plugins.update(cx, |_, window, _| window.activate_window());
                },
                None => crate::plugins_window::PluginsWindow::open(
                    app.read(cx).folders.clone(),
                    packages::plugins::list_file(),
                    move |plugins, cx| app.update(cx, |app, _| app.plugins = plugins),
                    cx,
                ),
            }
        });
    }
}

/// Reads the installed packages again in every main window. An installed
/// app watches no files, so the Plugins window says when they changed.
pub(crate) fn packages_changed(cx: &mut App) {
    for app in hub::every(cx) {
        app.update(cx, |app, cx| {
            app.reload_packages(cx);
        });
    }
}
