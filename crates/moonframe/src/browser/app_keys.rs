//! Keys a `ui.document` hands back to the app (its `app_keys`). The page
//! has the keyboard, so the app never sees them; the host's script reports
//! one ([`sealed::Reported::Key`]), checked against the element's list, and
//! it reaches the window the page is in as if typed there with nothing
//! focused: an open overlay's or popover's keys, the app's bindings, mods'
//! `keys` and menus' shortcuts take it.

use {
    super::{Event, Page, sealed},
    gpui_kit::{App, FocusHandle, Keystroke, Modifiers, Window},
    moonframe_core::Chord,
    std::{cell::RefCell, rc::Rc},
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
/// such as a search field, which then takes the keyboard from the page. A
/// field the key only shows, `ui.input { focus = true }`, takes focus as
/// the window draws next: the page looks once that frame is drawn. A
/// next-frame callback runs before its frame draws, hence two.
pub(super) fn dispatch(page: Rc<Page>, keystroke: Keystroke, cx: &mut App) {
    let Some(window) = page.window.get() else {
        return;
    };
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, window, cx| {
            let before = window.focused(cx);
            window.blur(cx);
            window.dispatch_keystroke(keystroke, cx);
            if window.focused(cx).is_some() {
                page.handoff.clear();
                page.release_keyboard();
                return;
            }
            if let Some(before) = &before {
                window.focus(before, cx);
            }
            page.handoff.wait(before);
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |window, cx| page.settle_key(window, cx));
            });
        });
    });
}

/// The focus a window had before a key a page handed it, kept until the
/// window draws next: if focus has moved by then, a field the key showed
/// took it.
#[derive(Default)]
pub(super) struct Handoff(RefCell<Option<Option<FocusHandle>>>);

impl Handoff {
    fn wait(&self, before: Option<FocusHandle>) {
        *self.0.borrow_mut() = Some(before);
    }

    fn clear(&self) {
        self.0.borrow_mut().take();
    }

    /// Whether the window drawn since the key focused something other than
    /// what was focused before it. Answers once per key.
    fn settle(&self, window: &Window, cx: &App) -> bool {
        let Some(before) = self.0.borrow_mut().take() else {
            return false;
        };
        window.focused(cx).is_some_and(|now| Some(now) != before)
    }
}

impl Page {
    /// Once its window drew after a key it handed back: the keyboard goes
    /// from the page to a field the key showed focused.
    fn settle_key(&self, window: &Window, cx: &App) {
        if self.handoff.settle(window, cx) {
            self.release_keyboard();
        }
    }

    fn release_keyboard(&self) {
        if let Some(view) = &*self.native.borrow() {
            view.blur();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::browser::Browsers,
        gpui_kit::{
            Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render,
            Styled as _, TestAppContext, Window, WindowHandle, div,
        },
        moonframe_core::{Browser, Look},
        std::{cell::Cell, sync::Arc},
    };

    /// A window's view: what was focused, and a field a key may focus, or
    /// show, focused as it draws, as `ui.input { focus = true }` is.
    struct Keys {
        root: FocusHandle,
        field: FocusHandle,
        show: Rc<Cell<bool>>,
        shown: bool,
    }

    impl Render for Keys {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if self.show.get() && !self.shown {
                self.shown = true;
                window.focus(&self.field, cx);
            }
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
            show: Rc::new(Cell::new(false)),
            shown: false,
        });
        let page = page(window, cx);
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
        assert_eq!(focused(cx), Some(field.clone()));
    }

    /// The page's word, once the window drew since its key: whether the
    /// keyboard goes to a field.
    fn settled(page: &Page, window: WindowHandle<Keys>, cx: &mut TestAppContext) -> bool {
        window
            .update(cx, |_, window, cx| page.handoff.settle(window, cx))
            .unwrap()
    }

    #[gpui_kit::test]
    fn a_handed_back_key_that_shows_a_focused_field_gives_it_the_keyboard(cx: &mut TestAppContext) {
        let show = Rc::new(Cell::new(false));
        let shows = show.clone();
        let window = cx.add_window(|_, cx| Keys {
            root: cx.focus_handle(),
            field: cx.focus_handle(),
            show: shows,
            shown: false,
        });
        let page = page(window, cx);
        let (root, field) = window
            .read_with(cx, |keys, _| (keys.root.clone(), keys.field.clone()))
            .unwrap();
        window
            .update(cx, |_, window, cx| window.focus(&root, cx))
            .unwrap();
        let _keys = cx.update(|cx| {
            cx.intercept_keystrokes(move |event, window, _| {
                if event.keystroke.key == "s" {
                    show.set(true);
                    window.refresh();
                }
            })
        });
        cx.run_until_parked();
        // A key that shows nothing new leaves the keyboard with the page.
        let key = |name: &str| keystroke(&Chord::parse_typed(name).unwrap());
        cx.update(|cx| dispatch(page.clone(), key("/"), cx));
        cx.run_until_parked();
        assert_eq!(
            window
                .update(cx, |_, window, cx| window.focused(cx))
                .unwrap(),
            Some(root)
        );
        assert!(!settled(&page, window, cx));
        // One whose field takes focus as the window draws gives it the
        // keyboard, once.
        cx.update(|cx| dispatch(page.clone(), key("s"), cx));
        cx.run_until_parked();
        assert_eq!(
            window
                .update(cx, |_, window, cx| window.focused(cx))
                .unwrap(),
            Some(field)
        );
        assert!(settled(&page, window, cx));
        assert!(!settled(&page, window, cx));
    }

    /// A page in `window`, as a `ui.document`'s would be.
    fn page(window: WindowHandle<Keys>, _: &mut TestAppContext) -> Rc<Page> {
        let mut browsers = Browsers::new(Arc::new(|| {}));
        let page = browsers
            .open("reader", &Browser {
                look: Look::default(),
                id: "brief".to_owned(),
                url: None,
                resume_url: None,
                zoom: 1.0,
                navigate: None,
                loading: None,
                folder: None,
                storage: None,
                profile: None,
                popups: Vec::new(),
                block: None,
                blocking: true,
            })
            .unwrap();
        page.window.set(Some(window.into()));
        page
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
