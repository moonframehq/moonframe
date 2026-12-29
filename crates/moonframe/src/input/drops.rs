//! Where in a field's text the pointer is, for files dropped in it.

use {super::Editor, gpui_kit::*};

impl Editor {
    /// The byte the caret would go before for a click at `position`.
    pub(crate) fn offset_at(&self, position: Point<Pixels>, cx: &App) -> usize {
        on_state!(self, |state| state
            .read(cx)
            .index_for_mouse_position(position)
            .0)
    }

    /// Where a caret at the byte `offset` stands: a line high, and no
    /// width. `None` out of view.
    pub(crate) fn caret_bounds(&self, offset: usize, cx: &App) -> Option<Bounds<Pixels>> {
        on_state!(self, |state| state
            .read(cx)
            .range_to_bounds(&(offset..offset)))
    }

    /// Takes the keyboard, with the caret at the byte `offset`.
    pub(crate) fn focus_at(&self, offset: usize, window: &mut Window, cx: &mut App) {
        self.select(offset..offset, cx);
        if !self.focus_handle(cx).is_focused(window) {
            self.focus(window, cx);
        }
    }
}
