//! Which of the kept fields go as others need the room.

use {
    super::{Field, MAX_FIELDS},
    gpui_kit::{App, Window, WindowId},
    std::collections::HashMap,
};

/// How many frames ago the window that drew a field most lately drew it,
/// from the frame of each window it was `seen` in: 0 in a window's latest
/// frame, the most when no open window drew it.
pub(super) fn age(seen: &HashMap<WindowId, u64>, frames: &HashMap<WindowId, u64>) -> u64 {
    seen.iter()
        .filter_map(|(id, seen)| Some(frames.get(id)?.saturating_sub(*seen)))
        .min()
        .unwrap_or(u64::MAX)
}

/// Makes room for one more field: drops those drawn the most frames of
/// their window ago (first those of closed windows), never one with focus.
pub(super) fn prune(
    fields: &mut HashMap<String, Field>,
    frames: &HashMap<WindowId, u64>,
    window: &Window,
    cx: &App,
) {
    let age = |field: &Field| age(&field.seen, frames);
    while fields.len() >= MAX_FIELDS {
        // Never one drawn in its window's latest frame: its text would be
        // lost as it is typed. A frame's fields are bounded by what a view
        // may draw.
        let oldest = fields
            .iter()
            .filter(|(_, field)| age(field) > 0)
            .filter(|(_, field)| !field.editor.focus_handle(cx).is_focused(window))
            .max_by_key(|(_, field)| age(field))
            .map(|(key, _)| key.clone());
        match oldest {
            Some(key) => fields.remove(&key),
            None => {
                tracing::warn!(
                    "more than {MAX_FIELDS} text fields are drawn at once; keeping them all"
                );
                return;
            },
        };
    }
}
