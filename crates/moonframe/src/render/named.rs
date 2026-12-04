//! Clickable rows, columns and items as named buttons in the accessibility
//! tree, so VoiceOver and automated UI checks find and press them by name,
//! and icon-only buttons named too.

use {
    gpui_kit::{component::button::Button as GpuiButton, *},
    moonframe_core::{Button, Item, Stack},
};

/// A `ui.button` named by [`Button::accessible_name`] where that is not
/// its label, as an icon-only one is named by its tooltip, else its icon.
pub(super) fn button(element: GpuiButton, button: &Button) -> GpuiButton {
    let name = button.accessible_name();
    if name.is_empty() || name == button.label {
        element
    } else {
        element.accessibility_label(name)
    }
}

/// A row or column that takes a click, as a button named by
/// [`Stack::accessible_name`]; any other stays out of the tree.
pub(super) fn stack<E: StatefulInteractiveElement>(element: E, stack: &Stack) -> E {
    if stack.clickable() {
        named_button(element, stack.accessible_name())
    } else {
        element
    }
}

/// An item that takes a click, as a button named by its label.
pub(super) fn item<E: StatefulInteractiveElement>(element: E, item: &Item) -> E {
    if item.action.is_some() || item.extras.copy.is_some() {
        named_button(element, item.accessible_name())
    } else {
        element
    }
}

fn named_button<E: StatefulInteractiveElement>(element: E, name: String) -> E {
    let element = element.role(Role::Button);
    if name.is_empty() {
        element
    } else {
        element.aria_label(name)
    }
}
