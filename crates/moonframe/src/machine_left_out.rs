//! Without `ui.machine` (the `machine` feature): nothing to do, and
//! [`crate::render`] says so where one is drawn.

use gpui_kit::{IntoElement, Keystroke, Window, WindowId, div};

pub(crate) fn sweep() -> impl IntoElement {
    div()
}

pub(crate) fn window_closed(_: WindowId) {}

pub(crate) fn keystroke(_: &Keystroke, _: usize, _: &Window) -> bool {
    false
}

pub(crate) fn typing(_: &Window) -> bool {
    false
}
