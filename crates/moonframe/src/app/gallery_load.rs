//! Loading what the Components window shows, once it is asked for: on
//! another thread behind a progress bar, then the live demos between frames.

use {super::MoonframeApp, gpui_kit::*, moonframe_core::PreparedCatalogue, std::time::Duration};

/// How long demos load before a frame and the input waiting get their turn:
/// under half of one at 120 Hz.
const SLICE: Duration = Duration::from_millis(3);
const PAUSE: Duration = Duration::from_millis(5);

impl MoonframeApp {
    /// The same as [`Self::show_component`], with everything loaded before
    /// it returns: for a window opened to be captured.
    pub(crate) fn show_component_loaded(&mut self, name: &str, cx: &mut Context<Self>) {
        self.workspace.show_demos(true);
        self.show_component(name, cx);
    }

    /// Has the Components window's content load, if it has not.
    pub(super) fn load_gallery(&mut self, cx: &mut Context<Self>) {
        if self.workspace.preparing_catalogue() {
            return;
        }
        let Some(job) = self.workspace.catalogue_job() else {
            self.workspace.show_demos(true);
            self.workspace.show_demo_next(&self.chosen);
            self.flush("gallery", cx);
            return;
        };
        cx.spawn(async move |app, cx| {
            let prepared = cx.background_spawn(async move { job.run() }).await;
            let shown = app.update(cx, |app, cx| app.show_gallery(prepared, cx));
            if !shown.unwrap_or(false) {
                return;
            }
            while app
                .update(cx, |app, cx| app.load_demos(cx))
                .unwrap_or(false)
            {
                cx.background_executor().timer(PAUSE).await;
            }
        })
        .detach();
    }

    /// Whether the demos can load now.
    fn show_gallery(
        &mut self,
        prepared: Option<PreparedCatalogue>,
        cx: &mut Context<Self>,
    ) -> bool {
        // Its window has closed.
        if !self.workspace.preparing_catalogue() {
            return false;
        }
        let Some(prepared) = prepared else {
            self.workspace.drop_catalogue();
            self.workspace.show_demos(true);
            self.flush("gallery", cx);
            return false;
        };
        if !self.workspace.show_catalogue(prepared, &self.chosen) {
            self.load_gallery(cx);
            return false;
        }
        cx.notify();
        true
    }

    /// Loads some of the demos, and says whether any is left.
    fn load_demos(&mut self, cx: &mut Context<Self>) -> bool {
        let left = self.workspace.load_more_demos(SLICE);
        self.flush("gallery", cx);
        cx.notify();
        left
    }
}
