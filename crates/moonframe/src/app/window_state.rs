//! The window as views read it, `app.window`.

use super::*;

/// The window as views see it. The title bar is hidden only where the
/// system went along: a Linux compositor may keep its own decorations.
pub(crate) fn window_state(titlebar: Titlebar, window: &Window, cx: &App) -> WindowState {
    window_state_under(titlebar, Pixels::ZERO, window, cx)
}

/// The state of the main window that is `id` to the hub and the providers.
pub(crate) fn main_state(id: u64, titlebar: Titlebar, window: &Window, cx: &App) -> WindowState {
    WindowState {
        id: Some(id),
        ..window_state(titlebar, window, cx)
    }
}

/// The same for a layout under a `bar` of the host's, that high, which is no
/// part of the size the mod reads.
pub(crate) fn window_state_under(
    titlebar: Titlebar,
    bar: Pixels,
    window: &Window,
    cx: &App,
) -> WindowState {
    let mut content = window.viewport_size();
    content.height -= bar;
    let platform = Platform::current();
    let titlebar = match (titlebar, platform, window.window_decorations()) {
        (Titlebar::Hidden, Platform::Linux, Decorations::Server) => Titlebar::System,
        (titlebar, ..) => titlebar,
    };
    WindowState {
        id: None,
        platform,
        titlebar,
        maximized: window.is_maximized(),
        fullscreen: window.is_fullscreen(),
        active: window.is_window_active(),
        hidden: staying::hidden(window),
        display: window
            .display(cx)
            .map(|display| display_number(display.id())),
        size: Some(points(content)),
    }
}

/// A window's size in whole points, as a mod reads them at the zoom.
fn points(size: Size<Pixels>) -> (u32, u32) {
    let whole = |length: Pixels| crate::zoom::unscaled(length).round().max(0.0) as u32;
    (whole(size.width), whole(size.height))
}

impl MoonframeApp {
    /// Whether the app's other windows have its bar, as the main one does.
    pub(crate) fn bars_windows(&self) -> bool {
        crate::window_bar::follows(self.chrome)
    }
}
