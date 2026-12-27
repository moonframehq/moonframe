//! The bar over the windows besides the main one, in an app whose main
//! window draws its own under a hidden title bar: Settings, Plugins, Themes,
//! the components browser and mods' windows then look as that one does, the
//! traffic lights over a quiet title, rather than under the system's bar.
//!
//! A mod's window that says who draws its title bar (`titlebar` in its
//! `window`) keeps what it says. macOS only: elsewhere a hidden title bar
//! takes the window's buttons with it, so the system's stays.

use {
    gpui_kit::{component::ActiveTheme as _, prelude::FluentBuilder as _, *},
    moonframe_core::{Chrome, Titlebar},
};

/// How high it is, at any zoom, as the traffic lights are.
pub(crate) const HEIGHT: f32 = 40.;
/// Where the first traffic light goes, for the three to be centered in it.
const LIGHTS: f32 = 14.;
/// The room they take, kept on both sides so that the title is centered.
const SIDE: f32 = 80.;

/// Whether the windows of an app whose main window has `chrome` have it.
pub(crate) fn follows(chrome: Chrome) -> bool {
    cfg!(target_os = "macos") && chrome.titlebar == Titlebar::Hidden
}

/// Whether a window that is `barred` shows its bar now: one that fills the
/// screen has none, as under the system's.
pub(crate) fn shown(barred: bool, window: &Window) -> bool {
    barred && !window.is_fullscreen()
}

/// `options` for a window titled `title`: with the bar when `barred`, else
/// the system's.
pub(crate) fn framed(
    title: impl Into<SharedString>,
    barred: bool,
    options: WindowOptions,
) -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: barred,
            traffic_light_position: barred.then(|| point(px(LIGHTS), px(LIGHTS))),
        }),
        app_owns_titlebar_drag: barred,
        ..options
    }
}

/// A part of the window's top, as high as the bar, that moves the window as
/// a title bar does.
#[derive(IntoElement)]
pub(crate) struct WindowBar {
    id: &'static str,
    title: Option<SharedString>,
    /// Room for the traffic lights, which are over it.
    lights: bool,
    line: bool,
}

impl WindowBar {
    /// The bar across a whole window, with a line under it.
    pub(crate) fn new(title: impl Into<SharedString>) -> Self {
        Self {
            id: "window-bar",
            title: Some(title.into()),
            lights: true,
            line: true,
        }
    }

    /// Over a sidebar that reaches the top: room for the traffic lights.
    #[cfg(feature = "connections")]
    pub(crate) fn over_sidebar() -> Self {
        Self {
            id: "window-bar-sidebar",
            title: None,
            lights: true,
            line: false,
        }
    }

    /// Over the page beside that sidebar, which it names.
    #[cfg(feature = "connections")]
    pub(crate) fn over_page(title: impl Into<SharedString>) -> Self {
        Self {
            id: "window-bar-page",
            title: Some(title.into()),
            lights: false,
            line: false,
        }
    }
}

impl RenderOnce for WindowBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The pointer went down on it: moving it now moves the window.
        let pressed = window.use_keyed_state(self.id, cx, |_, _| false);
        let (up, moved) = (pressed.clone(), pressed.clone());
        let theme = cx.theme();
        div()
            .id(self.id)
            .debug_selector(|| self.id.to_owned())
            .flex_none()
            .h(px(HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(if self.lights {
                SIDE
            } else {
                16.
            }))
            .text_sm()
            .text_color(theme.muted_foreground)
            .when(self.line, |bar| bar.border_b_1().border_color(theme.border))
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                pressed.update(cx, |pressed, _| *pressed = event.click_count < 2);
                if event.click_count == 2 {
                    // Zoom or minimize, as the user's settings say.
                    window.titlebar_double_click();
                }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                up.update(cx, |pressed, _| *pressed = false);
            })
            .on_mouse_move(move |event, window, cx| {
                let was = moved.update(cx, |pressed, _| std::mem::replace(pressed, false));
                if was && event.pressed_button == Some(MouseButton::Left) {
                    window.start_window_move();
                }
            })
            .children(
                self.title
                    .map(|title| div().min_w_0().truncate().child(title)),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not all of them: GPUI has a `test` of its own.
    use super::{Chrome, Titlebar, WindowOptions, follows, framed};

    #[test]
    fn windows_follow_the_main_ones_title_bar() {
        assert!(!follows(Chrome::default()));
        let hidden = Chrome {
            titlebar: Titlebar::Hidden,
            ..Default::default()
        };
        assert_eq!(follows(hidden), cfg!(target_os = "macos"));
    }

    #[test]
    fn only_a_barred_window_hides_the_systems_bar() {
        for barred in [true, false] {
            let options = framed("Themes", barred, WindowOptions::default());
            let titlebar = options.titlebar.unwrap_or_default();
            assert_eq!(titlebar.title.as_deref(), Some("Themes"));
            assert_eq!(titlebar.appears_transparent, barred);
            assert_eq!(titlebar.traffic_light_position.is_some(), barred);
            assert_eq!(options.app_owns_titlebar_drag, barred);
        }
    }
}
