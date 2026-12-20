//! A hosted GPUI strip. Its callbacks capture the serial of the buttons
//! actually drawn. An old click never acts on a newer proposal.
use {
    super::{Action, Channel, NAME, Phase},
    moonframe::{HostView, ViewInit, gpui_kit::*},
    moonframe_core::{Data, SHELL},
    std::{cell::Cell, rc::Rc},
};

impl Action {
    fn key(self) -> &'static str {
        match self {
            Self::Explain => "e",
            Self::Preview | Self::Verify => "r",
            Self::Apply | Self::Undo => "y",
            Self::Back => "n",
        }
    }

    fn label(self, phase: Phase, compact: bool) -> &'static str {
        match self {
            Self::Explain => "Explain Cabinet",
            Self::Back if phase == Phase::Preview => "Decline",
            Self::Back => "Close",
            Self::Preview if compact => "Preview undo",
            Self::Preview => "Preview compact",
            Self::Apply => "Apply compact",
            Self::Undo => "Undo compact",
            Self::Verify => "Check rows",
        }
    }
}

pub(super) struct Panel {
    channel: Rc<Channel>,
    serial: Option<u64>,
    drawn: Rc<Cell<Option<u64>>>,
    keys: Option<Subscription>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        if self.keys.is_some() {
            // A reload may destroy the hosted view before mounting its successor.
            self.drawn.set(None);
            self.channel.pending.set(None);
            self.channel.mounted.set(false);
        }
    }
}

impl Panel {
    pub(super) fn new(
        init: &ViewInit,
        window: &mut Window,
        cx: &mut Context<Self>,
        channel: Rc<Channel>,
    ) -> Self {
        Self::mount(
            init.owner() == SHELL && init.id() == NAME,
            init.props(),
            window,
            cx,
            channel,
        )
    }

    fn mount(
        eligible: bool,
        props: &Data,
        window: &mut Window,
        cx: &mut Context<Self>,
        channel: Rc<Channel>,
    ) -> Self {
        let drawn = Rc::new(Cell::new(None));
        let mut panel = Self {
            channel: channel.clone(),
            serial: None,
            drawn: drawn.clone(),
            keys: None,
        };
        if eligible && !channel.mounted.replace(true) {
            let id = window.window_handle().window_id();
            panel.keys = Some(cx.intercept_keystrokes(move |event, window, cx| {
                if id != window.window_handle().window_id() {
                    return;
                }
                let Some(serial) = drawn.get() else {
                    return;
                };
                let stroke = &event.keystroke;
                if channel.shortcut(serial, stroke) {
                    cx.stop_propagation();
                }
            }));
            panel.set_props(props, cx);
        }
        panel
    }
}

impl Channel {
    pub(super) fn shortcut(&self, serial: u64, stroke: &Keystroke) -> bool {
        let modifiers = Modifiers {
            platform: cfg!(target_os = "macos"),
            control: !cfg!(target_os = "macos"),
            shift: true,
            ..Default::default()
        };
        if stroke.modifiers != modifiers {
            return false;
        }
        let review = self.review.borrow();
        if serial != review.serial {
            return false;
        }
        for &action in review.actions() {
            if stroke.key.eq_ignore_ascii_case(action.key()) {
                self.send(serial, action);
                return true;
            }
        }
        false
    }
}

impl HostView for Panel {
    fn set_props(&mut self, props: &Data, _: &mut Context<Self>) {
        self.drawn.set(None);
        self.serial = props.as_str().and_then(|v| v.parse().ok());
        if self.keys.is_some()
            && let Some(serial) = self.serial
            && self.channel.review.borrow().phase == Phase::Checking
        {
            self.channel.send(serial, Action::Verify);
        }
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut strip = div()
            .size_full()
            .flex()
            .items_center()
            .justify_end()
            .gap_2();
        let review = self.channel.review.borrow();
        let serial = review.serial;
        self.drawn.set(None);
        if self.keys.is_none() || self.serial != Some(serial) {
            return strip;
        }
        self.drawn.set(Some(serial));
        for &action in review.actions() {
            let channel = self.channel.clone();
            let drawn = self.drawn.clone();
            let label = action.label(review.phase, review.compact());
            let chord = if cfg!(target_os = "macos") {
                "⇧⌘"
            } else {
                "Ctrl Shift "
            };
            let primary = matches!(action, Action::Apply | Action::Undo);
            strip = strip.child(
                div()
                    .id((action.key(), serial))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_md()
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .bg(rgb(if primary {
                        0xffca58
                    } else {
                        0x155366
                    }))
                    .text_color(rgb(if primary {
                        0x073947
                    } else {
                        0xfffefa
                    }))
                    .hover(|s| {
                        s.bg(rgb(if primary {
                            0xffdb88
                        } else {
                            0x20697c
                        }))
                    })
                    .text_sm()
                    .child(label)
                    .child(
                        div()
                            .text_xs()
                            .child(format!("{chord}{}", action.key().to_uppercase())),
                    )
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |event, _, _| {
                        if drawn.get() == Some(serial)
                            && event.standard_click()
                            && event.click_count() == 1
                        {
                            channel.send(serial, action);
                        }
                    }),
            );
        }
        strip
    }
}

#[cfg(all(test, feature = "capture"))]
#[::core::prelude::v1::test]
#[allow(clippy::unwrap_used)]
fn review_shortcut_keeps_window_focus() {
    let (channel, _, _agent) = Channel::connect(super::Review::new("main.luau".into()).unwrap());
    channel.wake.replace(Some(std::sync::Arc::new(|| {})));
    let mut cx = TestAppContext::single();
    let focus = cx.update(|cx| cx.focus_handle());
    let (panel, test) = cx.add_window_view(|window, cx| {
        focus.focus(window, cx);
        Panel::mount(true, &"1".into(), window, cx, channel.clone())
    });
    let chord = if cfg!(target_os = "macos") {
        "cmd-shift-e"
    } else {
        "ctrl-shift-e"
    };
    test.simulate_keystrokes(chord);
    assert!(matches!(channel.pending.take(), Some((1, Action::Explain))));
    test.update(|window, _| assert!(focus.is_focused(window)));
    let size = test.update(|window, _| window.viewport_size());
    test.simulate_click(
        point(size.width - px(40.), size.height / 2.),
        Modifiers::default(),
    );
    assert!(matches!(channel.pending.take(), Some((1, Action::Explain))));
    test.update(|window, _| assert!(focus.is_focused(window)));
    panel.update(test, |panel, cx| panel.set_props(&"999".into(), cx));
    test.simulate_keystrokes(chord);
    assert!(channel.pending.take().is_none());

    // Retire the owner while another reference to its drawn serial exists.
    let old = panel.read_with(test, |panel, _| panel.drawn.clone());
    old.set(Some(1));
    channel.send(1, Action::Explain);
    test.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            *panel = Panel::mount(false, &Data::Nil, window, cx, channel.clone());
            assert!(channel.pending.get().is_none());
            assert!(old.get().is_none());
            *panel = Panel::mount(true, &"1".into(), window, cx, channel.clone());
            cx.notify();
        });
    });
    test.simulate_keystrokes(chord);
    assert!(matches!(channel.pending.take(), Some((1, Action::Explain))));
}
