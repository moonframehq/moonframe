//! Launcher mode: the main window is a launcher's (Spotlight's, Alfred's)
//! that one system-wide shortcut shows over whatever app is in front, and
//! hides again. An app asks with
//! [`Moonframe::launcher`](crate::Moonframe::launcher).
//!
//! Showing it must feel instant, so nothing is made at the press: the window
//! opens once, hidden, and stays. The shortcut shows it directly, before any
//! mod hears of it; on macOS, what changed while it was hidden is drawn in
//! the same step that orders it in, so no old frame flashes. A click
//! elsewhere, Escape (`close-window`) or the shortcut hides it, and the app
//! that was in front has the keyboard back.
//!
//! The window is transparent and paints no background: the shell draws the
//! launcher's shape and shadow in it, so growing with results never resizes a
//! window.
//!
//! It is a kind of [`panel`](crate::panel), whose window commands it shares,
//! on macOS (`launcher/macos.rs`), Windows and Linux (`launcher/desktop.rs`),
//! with the `launcher` feature; elsewhere the window is a normal one. A
//! Wayland desktop gives an app no shortcut and no place of its own to put a
//! window, so there the launcher is an X11 window, through XWayland, and
//! starting the app again shows or hides it: the user has the desktop's own
//! settings run that on a shortcut.
//!
//! On macOS `MOONFRAME_LAUNCHER_LOG=/abs/file.jsonl` logs what each press
//! took, and `MOONFRAME_LAUNCHER_BENCH=200` shows and hides it that many
//! times, then quits.

mod again;
#[cfg(all(feature = "launcher", any(target_os = "linux", windows)))]
mod desktop;
#[cfg(all(feature = "launcher", target_os = "macos"))]
mod macos;
#[cfg(all(feature = "launcher", windows))]
#[path = "launcher/windows.rs"]
mod system;
#[cfg(all(feature = "launcher", target_os = "linux"))]
#[path = "launcher/x11.rs"]
mod system;
#[cfg(all(feature = "launcher", target_os = "macos"))]
mod timing;

pub(crate) use again::Again;
#[cfg(all(feature = "launcher", any(target_os = "linux", windows)))]
pub(crate) use desktop::{attach, hide, is, on, show, start, toggle};
#[cfg(all(feature = "launcher", target_os = "macos"))]
pub(crate) use macos::{attach, hide, is, on, show, start, toggle};

#[cfg(not(all(
    feature = "launcher",
    any(target_os = "linux", target_os = "macos", windows)
)))]
mod left_out {
    use gpui_kit::{App, Window};

    pub(crate) fn start(_: &str, _: &mut App) {}

    pub(crate) fn on() -> bool {
        false
    }

    pub(crate) fn is(_: &Window) -> bool {
        false
    }

    pub(crate) fn attach(_: &mut Window, _: &mut App) {}

    pub(crate) fn show() {}

    pub(crate) fn hide() {}

    pub(crate) fn toggle() {}
}
#[cfg(not(all(
    feature = "launcher",
    any(target_os = "linux", target_os = "macos", windows)
)))]
pub(crate) use left_out::{attach, hide, is, on, show, start, toggle};

use gpui_kit::{
    Application, Context, Window, WindowBackgroundAppearance, WindowKind, WindowOptions,
};

/// The main window's options, as a launcher when the app is one.
pub(crate) fn options(options: WindowOptions) -> WindowOptions {
    if !on() {
        return options;
    }
    #[cfg(all(feature = "launcher", any(target_os = "linux", windows)))]
    if let Some(bounds) = &options.window_bounds {
        desktop::sized(bounds.get_bounds().size);
    }
    WindowOptions {
        // An X11 pop-up has no window manager to hand it the keyboard, which
        // XWayland then never does; see `launcher/x11.rs`.
        kind: if cfg!(target_os = "linux") {
            WindowKind::Normal
        } else {
            WindowKind::PopUp
        },
        titlebar: None,
        window_background: WindowBackgroundAppearance::Transparent,
        // Not slowed as a window without focus is.
        inactive_frame_interval: None,
        ..options
    }
}

/// Hides the launcher when `window` loses the keyboard. On macOS AppKit tells
/// `launcher/macos.rs` itself.
pub(crate) fn follow<T: 'static>(window: &mut Window, cx: &mut Context<T>) {
    #[cfg(all(feature = "launcher", any(target_os = "linux", windows)))]
    cx.observe_window_activation(window, |_, window, cx| {
        if !window.is_window_active() {
            desktop::focus_lost(cx);
        }
    })
    .detach();
    #[cfg(not(all(feature = "launcher", any(target_os = "linux", windows))))]
    let _ = (window, cx);
}

/// `application`, on X11 where it can be when the app is a launcher (`asked`):
/// see the module. Before it runs.
#[cfg(all(feature = "launcher", target_os = "linux"))]
pub(crate) fn windowing(application: Application, asked: bool) -> Application {
    use gpui_kit::{GraphicalEnvironment, WindowingRequest};

    let mut environment = GraphicalEnvironment::detect();
    let x11 = environment
        .x11_display
        .as_ref()
        .is_some_and(|display| !display.is_empty());
    if !asked || !x11 {
        return application;
    }
    environment.wayland_display = None;
    application.with_windowing(WindowingRequest::Windowed(environment))
}

#[cfg(not(all(feature = "launcher", target_os = "linux")))]
pub(crate) fn windowing(application: Application, _: bool) -> Application {
    application
}
