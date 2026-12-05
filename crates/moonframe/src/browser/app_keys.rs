//! Keys a `ui.document` hands back to the app (its `app_keys`). The page
//! has the keyboard, so the app never sees them; the host's script reports
//! one ([`sealed::Reported::Key`]), checked against the element's list, and
//! it reaches the window the page is in as if typed there with nothing
//! focused: an open overlay's or popover's keys, the app's bindings, mods'
//! `keys` and menus' shortcuts take it.

use {
    super::{Event, Page, sealed},
    gpui_kit::{App, Keystroke, Modifiers},
    moonframe_core::Chord,
    std::rc::Rc,
};

/// The keystroke `chord` is, as the window reports it typed: `?` is its
/// own key, `shift-j` the `j` key with shift.
pub(super) fn keystroke(chord: &Chord) -> Keystroke {
    Keystroke {
        modifiers: Modifiers {
            alt: chord.alt,
            shift: chord.shift,
            ..Modifiers::default()
        },
        key: chord.key.clone(),
        // What it types, filled in as GPUI fills a simulated key's.
        key_char: None,
    }
}

impl Page {
    /// The keystroke `event` hands the app: a key the document reported,
    /// if its element lists that key.
    pub(super) fn app_key(&self, event: &Event) -> Option<Keystroke> {
        let Event::Document(sealed::Reported::Key { key, alt, shift }) = event else {
            return None;
        };
        let document = self.document.as_ref()?.borrow();
        document.app_key(key, *alt, *shift).map(keystroke)
    }
}

/// Types `keystroke` into the window `page` is in, on a later turn: the
/// app's handlers it reaches update the app, which is being updated now.
/// Nothing in the window is focused while it is handled, as nothing there
/// has the keyboard; what was comes back unless the key focused something,
/// such as a search field, which then takes the keyboard from the page.
pub(super) fn dispatch(page: Rc<Page>, keystroke: Keystroke, cx: &mut App) {
    let Some(window) = page.window.get() else {
        return;
    };
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            let before = window.focused(cx);
            window.blur(cx);
            window.dispatch_keystroke(keystroke, cx);
            match (window.focused(cx), before) {
                (Some(_), _) => {
                    if let Some(view) = &*page.native.borrow() {
                        view.blur();
                    }
                },
                (None, Some(before)) => window.focus(&before, cx),
                (None, None) => {},
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(name: &str) -> Chord {
        Chord::parse_typed(name).unwrap_or_else(|problem| panic!("{name}: {problem}"))
    }

    #[test]
    fn a_handed_back_key_is_its_chord_as_the_window_types_it() {
        for (name, key, alt, shift) in [
            ("/", "/", false, false),
            ("?", "?", false, false),
            ("escape", "escape", false, false),
            ("alt-up", "up", true, false),
            ("alt-shift-down", "down", true, true),
            ("shift-j", "j", false, true),
        ] {
            let typed = keystroke(&chord(name));
            assert_eq!(typed.key, key, "{name}");
            assert_eq!(
                (typed.modifiers.alt, typed.modifiers.shift),
                (alt, shift),
                "{name}"
            );
            assert!(
                !(typed.modifiers.control || typed.modifiers.platform || typed.modifiers.function),
                "{name}"
            );
            // The app's own matching (menus, mods' keys) takes it as the
            // chord it is.
            let pressed = moonframe_core::Pressed {
                key: &typed.key,
                text: typed.key_char.as_deref(),
                ctrl: typed.modifiers.control,
                alt: typed.modifiers.alt,
                shift: typed.modifiers.shift,
                cmd: typed.modifiers.platform,
            };
            assert!(
                chord(name).matches(&pressed, cfg!(target_os = "macos")),
                "{name}"
            );
        }
    }
}
