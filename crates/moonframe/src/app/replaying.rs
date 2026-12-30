//! What a replay does to the window that the app's user would: its size, look
//! and fields (`crate::replay`).

use super::*;

impl MoonframeApp {
    /// The window that is recorded.
    pub(crate) fn main_window(&self) -> WindowId {
        self.main_window
    }

    /// Whether the terminal at `key` was opened, and its shell with it.
    #[cfg(all(test, feature = "markdown", feature = "alacritty"))]
    pub(crate) fn has_terminal(&self, key: &str) -> bool {
        self.terminals.inspect(key).is_some()
    }

    /// Shows what the window looked like, without keeping it as a choice.
    pub(crate) fn replay_look(
        &mut self,
        look: &moonframe_replay::Look,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let appearance = if look.dark {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        let zoomed = crate::zoom::set_scale(look.zoom);
        self.workspace.set_zoom(crate::zoom::scale());
        if zoomed || self.look.appearance != appearance {
            self.look.appearance = appearance;
            self.apply_theme(cx);
        }
        if let Some(dark) = look.system_dark {
            self.workspace.set_system_dark(dark);
        }
        self.workspace.set_window(WindowState {
            active: look.active,
            fullscreen: look.fullscreen,
            size: Some((look.width, look.height)),
            ..main_state(self.id, self.chrome.titlebar, window, cx)
        });
        cx.notify();
    }

    /// Puts `text` in the field at `key`. False while it is not drawn.
    pub(crate) fn replay_field(
        &self,
        key: &str,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.inputs.replay(key, text, window, cx)
    }
}
