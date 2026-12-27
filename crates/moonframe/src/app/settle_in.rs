//! What a new window leaves for right after it shows. The user waits for
//! none of it, and at launch it took longer than the app's own views did.

use {
    super::{MoonframeApp, live_settings},
    gpui_kit::Context,
    moonframe_core::Workspace,
    std::time::Duration,
};

/// Long enough for the first frame to be on screen.
const SHOWN: Duration = Duration::from_millis(20);

impl MoonframeApp {
    /// Has the window's app and settings watched for changes, and its menus
    /// made, once it shows. The app's `first` window alone finds no menus there: a
    /// later one has its own at once, as another may be in front next. Says
    /// whether the app will be watched.
    pub(super) fn settle_in(workspace: &Workspace, first: bool, cx: &mut Context<Self>) -> bool {
        if !first {
            crate::host_menus::install_for(workspace, cx);
        }
        cx.spawn(async move |this, cx| {
            // A test's clock stands still.
            if !cfg!(test) {
                cx.background_executor().timer(SHOWN).await;
            }
            let _ = this.update(cx, |this, cx| {
                if first {
                    crate::host_menus::install_for(&this.workspace, cx);
                }
                this.rewatch(cx);
                this._settings_watcher = live_settings::watching(&this.folders, cx);
            });
        })
        .detach();
        super::watch::watches(workspace)
    }
}
