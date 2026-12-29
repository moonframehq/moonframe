//! The question about a plugin an agent wants on, off or loaded again: over
//! the whole window, with a row for each thing it asks to do. GPUI draws it
//! above all a mod can draw, and it has the keyboard, so no plugin can cover
//! it, answer it, or look like it with the window dimmed behind.

use {
    crate::{
        packages::plugins::{Ask, Managed},
        plugins_window::{
            asks,
            tile::{self, Picture},
        },
    },
    futures::channel::oneshot,
    gpui_kit::{
        component::{
            ActiveTheme as _,
            button::{Button, ButtonVariants as _},
        },
        prelude::FluentBuilder as _,
        *,
    },
};

/// What the user reads before they say yes.
#[derive(Clone)]
pub(super) struct Question {
    pub(super) heading: String,
    /// What the plugin says of itself.
    description: String,
    picture: Option<Picture>,
    pub(super) asks: Vec<Ask>,
    /// What else would load, a line each.
    pub(super) also: Vec<String>,
    /// What the button that says yes reads.
    yes: &'static str,
}

/// Yes, and no, as a prompt numbers its answers.
const YES: usize = 0;
const NO: usize = 1;

impl Question {
    pub(super) fn new(
        verb: &str,
        yes: &'static str,
        plugin: &Managed,
        asks: Vec<Ask>,
        also: &[String],
    ) -> Self {
        let icon = plugin.icon.clone().map(Picture::from);
        let miniature = || plugin.miniature.clone().map(Picture::Miniature);
        Self {
            heading: format!("{verb} “{}”?", plugin.title),
            description: plugin.description.clone(),
            picture: icon.or_else(miniature),
            asks,
            also: also.to_vec(),
            yes,
        }
    }

    /// How many characters the user would have to read.
    pub(super) fn length(&self) -> usize {
        let asks = self.asks.iter().map(|ask| &ask.what);
        asks.chain(&self.also)
            .map(|line| line.chars().count())
            .sum()
    }

    /// Shows it over `window`; `true` once the user said yes. Left alone for
    /// `patience`, it goes away as a no.
    pub(super) fn put(
        self,
        patience: std::time::Duration,
        window: &mut Window,
        cx: &mut App,
    ) -> impl Future<Output = bool> + use<> {
        let heading = self.heading.clone();
        // For this one alone: other questions stay the system's.
        let id = window.window_handle().window_id();
        cx.set_prompt_builder(move |_, _, _, _, handle, window, cx| {
            let dialog = cx.new(|cx| Dialog::new(self.clone(), patience, id, cx));
            handle.with_view(dialog, window, cx)
        });
        let answers = &["Yes", "No"];
        let answer: oneshot::Receiver<usize> =
            window.prompt(PromptLevel::Warning, &heading, None, answers, cx);
        cx.reset_prompt_builder();
        window.refresh();
        async move { answer.await == Ok(YES) }
    }
}

struct Dialog {
    question: Question,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// The answer Enter gives: none until the user picks one with Tab or the
    /// arrows, as they may be typing when this comes up.
    picked: Option<usize>,
    _patience: Task<()>,
    _keys: Subscription,
}

impl EventEmitter<PromptResponse> for Dialog {}

impl Focusable for Dialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Dialog {
    /// `question`, over the window `id`.
    fn new(
        question: Question,
        patience: std::time::Duration,
        id: WindowId,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.entity().downgrade();
        // Before any shortcut, as one that takes Tab would leave the user
        // without a way to pick an answer.
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let Keystroke { modifiers, key, .. } = &event.keystroke;
            // Those with a modifier are the app's still, such as quitting.
            let its = window.window_handle().window_id() == id && window.has_active_prompt();
            if !its || event.keystroke.is_modifier_key() || modifiers.platform || modifiers.control
            {
                return;
            }
            if this.update(cx, |this, cx| this.key(key, cx)).is_ok() {
                cx.stop_propagation();
            }
        });
        Self {
            question,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            picked: None,
            _patience: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(patience).await;
                let _ = this.update(cx, |_, cx| cx.emit(PromptResponse(NO)));
            }),
            _keys: keys,
        }
    }

    fn key(&mut self, key: &str, cx: &mut Context<Self>) {
        match key {
            "escape" => cx.emit(PromptResponse(NO)),
            "tab" | "left" | "right" => {
                self.picked = Some(match self.picked {
                    Some(NO) => YES,
                    _ => NO,
                });
                cx.notify();
            },
            "enter" | "space" => {
                if let Some(picked) = self.picked {
                    cx.emit(PromptResponse(picked));
                }
            },
            "up" | "down" => {
                let step = px(if key == "up" {
                    40.
                } else {
                    -40.
                });
                let (at, most) = (self.scroll.offset(), self.scroll.max_offset());
                let y = (at.y + step).clamp(-most.y, px(0.));
                self.scroll.set_offset(point(at.x, y));
                cx.notify();
            },
            _ => {},
        }
    }

    fn header(&self, cx: &App) -> Div {
        let theme = cx.theme();
        let question = &self.question;
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .child(tile::square(question.picture.as_ref(), theme))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(question.heading.clone()),
                    )
                    .when(!question.description.is_empty(), |words| {
                        words.child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(question.description.clone()),
                        )
                    }),
            )
    }

    fn rows(&self, cx: &App) -> Vec<Div> {
        let theme = cx.theme();
        let Question { asks, also, .. } = &self.question;
        let mut rows = asks::rows(asks, theme);
        if rows.is_empty() && also.is_empty() {
            let what = "It only draws in the app's window.";
            rows.push(asks::row(
                "shield-check",
                "Nothing beyond the app",
                what,
                theme,
            ));
        }
        if !also.is_empty() {
            let title = "Load what else changed";
            rows.push(asks::row("refresh-cw", title, also.join("\n"), theme));
        }
        rows
    }

    /// How many things the list holds, so one out of sight is missed by
    /// nobody.
    fn count(&self) -> String {
        let count = self.question.asks.len() + usize::from(!self.question.also.is_empty());
        let agent = "An agent in a chat asks for this.";
        match count {
            0 => agent.to_owned(),
            1 => format!("{agent} It needs 1 permission:"),
            _ => format!("{agent} It needs {count} permissions:"),
        }
    }

    fn button(&self, answer: usize, cx: &Context<Self>) -> Div {
        let picked = self.picked == Some(answer);
        let (id, label) = match answer {
            YES => ("agent-asks-yes", self.question.yes),
            _ => ("agent-asks-no", "Don't Allow"),
        };
        let button = Button::new(id)
            .debug_selector(move || id.to_owned())
            .label(label)
            .when(answer == YES, |button| button.primary())
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(answer))));
        // The ring of what Enter would press; its room is always there.
        let ring = match picked {
            true => cx.theme().ring,
            false => transparent_black(),
        };
        div()
            .p(px(2.))
            .rounded(cx.theme().radius + px(4.))
            .border_2()
            .border_color(ring)
            .child(button)
    }
}

impl Render for Dialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let card = div()
            .id("agent-asks")
            .debug_selector(|| "agent-asks".to_owned())
            .role(Role::AlertDialog)
            .aria_label(self.question.heading.clone())
            .w_full()
            .max_w(px(480.))
            .max_h_full()
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .rounded(px(16.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .shadow_xl()
            .child(self.header(cx))
            .child(
                div()
                    .flex_none()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(self.count()),
            )
            .child(asks::boxed(self.rows(cx), &self.scroll, theme))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .justify_end()
                    .gap_1()
                    // The ring's room lies outside the card's column.
                    .m(px(-4.))
                    .child(self.button(NO, cx))
                    .child(self.button(YES, cx)),
            );
        // Outside the window's own root, which sets these for all else.
        div()
            .track_focus(&self.focus)
            .size_full()
            .occlude()
            .cursor_default()
            .p_6()
            .flex()
            .items_center()
            .justify_center()
            .bg(black().opacity(0.5))
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .text_color(theme.foreground)
            .child(crate::browser::cover())
            .child(card)
    }
}
