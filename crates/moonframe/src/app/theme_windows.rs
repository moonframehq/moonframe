//! Opening the Themes window, and reading the user's own themes again as it
//! opens, so a file added or changed since is in it.

use super::*;

impl MoonframeApp {
    /// Opens the theme picker's window, or raises it.
    pub(crate) fn show_themes(&mut self, cx: &mut Context<Self>) {
        self.read_own_themes(cx);
        // After this update, as for the component browser.
        let app = cx.entity();
        windows::after_opening(cx, move |cx| {
            let open = (app.read(cx).themes).filter(|picker| windows::is_open(*picker, cx));
            match open {
                Some(picker) => {
                    let _ = picker.update(cx, |_, window, _| window.activate_window());
                },
                None => ThemePicker::open(
                    app.clone(),
                    move |picker, cx| app.update(cx, |app, _| app.themes = picker),
                    cx,
                ),
            }
        });
    }

    /// Reads them off the main thread; every main window then takes up what
    /// changed.
    fn read_own_themes(&self, cx: &mut Context<Self>) {
        let settings = self.folders.settings();
        let read = cx.background_spawn(async move { themes::own::load(&settings) });
        cx.spawn(async move |_, cx| {
            if !read.await {
                return;
            }
            cx.update(|cx| {
                for app in hub::every(cx) {
                    app.update(cx, |app, cx| app.own_themes_changed(cx));
                }
            });
        })
        .detach();
    }

    pub(crate) fn own_themes_changed(&mut self, cx: &mut Context<Self>) {
        for (slot, dark) in [
            (&mut self.look.light_scheme, false),
            (&mut self.look.dark_scheme, true),
        ] {
            refresh(slot, dark);
        }
        // Someone may be previewing already: that theme as it is now.
        if let Some(Some(previewed)) = self.look.preview {
            self.look.preview = Some(themes::find(previewed.name).or(Some(previewed)));
        }
        self.apply_theme(cx);
        cx.notify();
    }
}

/// The picked theme as its file has it now. One whose file is gone, or is
/// for the other appearance now, stays as it was until the next launch.
fn refresh(slot: &mut Option<&'static Scheme>, dark: bool) {
    let Some(scheme) = slot else {
        return;
    };
    if let Ok(Some(read)) = themes::fits(scheme.name, dark) {
        *slot = Some(read);
    }
}
