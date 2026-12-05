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
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::browser::Browsers,
        gpui_kit::{
            Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
            Styled as _, TestAppContext, Window, div,
        },
        moonframe_core::{Browser, Look},
        std::{cell::RefCell, sync::Arc},
    };

    /// A window's view: what was focused, and a field a key may focus.
    struct Keys {
        root: FocusHandle,
        field: FocusHandle,
    }

    impl Render for Keys {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .track_focus(&self.root)
                .child(div().size_full().track_focus(&self.field))
        }
    }

    #[gpui_kit::test]
    fn a_handed_back_key_reaches_the_window_unfocused_and_focus_comes_back(
        cx: &mut TestAppContext,
    ) {
        let window = cx.add_window(|_, cx| Keys {
            root: cx.focus_handle(),
            field: cx.focus_handle(),
        });
        let mut browsers = Browsers::new(Arc::new(|| {}));
        let page = browsers
            .open("reader", &Browser {
                look: Look::default(),
                id: "brief".to_owned(),
                url: None,
                zoom: 1.0,
                navigate: None,
                loading: None,
                folder: None,
                storage: None,
            })
            .unwrap();
        page.window.set(Some(window.into()));
        let (root, field) = window
            .read_with(cx, |keys, _| (keys.root.clone(), keys.field.clone()))
            .unwrap();
        let field_for_keys = field.clone();
        let focused = |cx: &mut TestAppContext| {
            window
                .update(cx, |_, window, cx| window.focused(cx))
                .unwrap()
        };
        window
            .update(cx, |_, window, cx| window.focus(&root, cx))
            .unwrap();
        // The app takes keys as it does (`crate::keys`), whatever is
        // focused; `?` here focuses the field, as a search key would.
        let seen = Rc::new(RefCell::new(Vec::new()));
        let heard = seen.clone();
        let _keys = cx.update(|cx| {
            cx.intercept_keystrokes(move |event, window, cx| {
                let key = event.keystroke.key.clone();
                heard
                    .borrow_mut()
                    .push((key.clone(), window.focused(cx).is_some()));
                if key == "?" {
                    window.focus(&field_for_keys, cx);
                }
            })
        });
        cx.run_until_parked();
        // Typed with nothing focused; what was focused comes back.
        cx.update(|cx| {
            dispatch(
                page.clone(),
                keystroke(&Chord::parse_typed("/").unwrap()),
                cx,
            )
        });
        cx.run_until_parked();
        assert_eq!(*seen.borrow(), [("/".to_owned(), false)]);
        assert_eq!(focused(cx), Some(root.clone()));
        // A key that focuses a field leaves it focused.
        cx.update(|cx| {
            dispatch(
                page.clone(),
                keystroke(&Chord::parse_typed("?").unwrap()),
                cx,
            )
        });
        cx.run_until_parked();
        assert_eq!(seen.borrow().last(), Some(&("?".to_owned(), false)));
        assert_eq!(focused(cx), Some(field));
    }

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
