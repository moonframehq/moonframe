//! What the window shares about how it looks and what is held: the
//! appearance, dark mode, zoom and modifier keys, each drawing the views
//! again when it changes.

use super::*;

impl Workspace {
    /// Shares the appearance the user chose as `app.appearance.mode`,
    /// beside `dark` (what the window is) and the app's `fields`, drawing
    /// the views again when it changed.
    pub fn set_appearance(&mut self, mode: Appearance, fields: BTreeMap<String, Data>) {
        let appearance = (mode, fields);
        if self.appearance != appearance {
            self.appearance = appearance;
            self.redraw();
        }
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
        self.redraw();
    }

    /// Shares whether the system is dark as `app.appearance.system_dark`,
    /// whatever the window is (a mod cycling system, its opposite, its own
    /// reads it), drawing the views again when it changed.
    /// Whether the system is dark, as last told; `None` until then.
    pub fn system_dark(&self) -> Option<bool> {
        self.system_dark
    }

    pub fn set_system_dark(&mut self, dark: bool) {
        if self.system_dark != Some(dark) {
            self.system_dark = Some(dark);
            self.redraw();
        }
    }

    /// Shares the page zoom as `app.zoom`, drawing the views again when it
    /// changed.
    pub fn set_zoom(&mut self, zoom: f32) {
        if self.zoom != zoom {
            self.zoom = zoom;
            self.redraw();
        }
    }

    /// Modifier keys currently held in the active window, as views see them
    /// in `app.modifiers`.
    pub fn modifiers(&self) -> Held {
        self.modifiers
    }

    /// Updates `app.modifiers` and redraws only views that read it. Returns
    /// whether the held modifiers changed.
    pub fn set_modifiers(&mut self, modifiers: Held) -> bool {
        if self.modifiers == modifiers {
            return false;
        }
        self.modifiers = modifiers;
        self.redraw();
        true
    }
}
