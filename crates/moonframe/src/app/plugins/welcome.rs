//! A plugin the user just turned on, or installed, hears so in the front
//! window, where it may have the app go to it (`app:show`).

use {super::*, gpui_kit::App};

impl MoonframeApp {
    /// Tells the plugin in `folder`, as the app's layers name it, that it was
    /// just turned on. Whether the app went to it.
    pub(crate) fn welcome_plugin(&mut self, folder: &Path, cx: &mut Context<Self>) -> bool {
        let shown = self.workspace.plugin_turned_on(folder);
        self.forward("plugin turned on", cx);
        report(&self.workspace);
        cx.notify();
        shown
    }
}

/// [`MoonframeApp::welcome_plugin`], in the front main window.
pub(crate) fn welcome(folder: &Path, cx: &mut App) {
    if let Some(app) = hub::front(cx) {
        app.update(cx, |app, cx| app.welcome_plugin(folder, cx));
    }
}
