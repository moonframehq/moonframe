//! What asks about the field with keyboard focus.

use {
    super::{Editor, Inputs, Wiring},
    gpui_kit::*,
};

/// What puts a text where a field's caret is.
pub(crate) type PutBack = Box<dyn FnOnce(String, &mut Window, &mut App)>;

impl Inputs {
    /// Whether a field has keyboard focus in `window`.
    pub(crate) fn any_focused(&self, window: &Window, cx: &App) -> bool {
        // Without the field's text, which a keystroke has no use for.
        self.0.borrow().fields.values().any(|field| {
            field.mounted.upgrade().is_some() && field.editor.focus_handle(cx).is_focused(window)
        })
    }

    /// The field with keyboard focus in `window`, if any.
    pub(crate) fn focused(&self, window: &Window, cx: &App) -> Option<(Wiring, String)> {
        let registry = self.0.borrow();
        registry
            .fields
            .values()
            .find(|field| {
                field.mounted.upgrade().is_some()
                    && field.editor.focus_handle(cx).is_focused(window)
            })
            .map(|field| (field.wiring.clone(), field.editor.value(cx).to_string()))
    }

    /// What puts a text back in the field focused now, for one taken from a
    /// paste that then couldn't be used.
    pub(crate) fn put_back(&self, window: &Window, cx: &App) -> Option<PutBack> {
        let editor = self.editor(None, window, cx)?;
        Some(Box::new(move |text, window, cx| {
            on_state!(&editor, |state| state.update(cx, |state, cx| {
                state.replace(text, window, cx);
            }));
        }))
    }
}
