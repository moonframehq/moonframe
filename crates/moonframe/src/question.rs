//! A question of the app's own, in the app's look: a card over the whole
//! window, dimmed behind. GPUI draws it above all a mod can draw, and it has
//! the keyboard, so no mod can cover it, answer it, or look like it. One an
//! agent asks goes in its chat instead while that shows: see [`in_chat`].
//!
//! An answer other than no counts only once the card has been up for
//! [`ARMS`]: a click or key meant for what was there before agrees to nothing.

use {
    crate::plugins_window::asks,
    futures::channel::oneshot,
    gpui_kit::{
        component::{
            ActiveTheme as _, Icon, Theme,
            button::{Button, ButtonVariants as _},
            scroll::{Scrollbar, ScrollbarMode},
        },
        prelude::FluentBuilder as _,
        *,
    },
    std::time::Duration,
};

/// How long the card shows before an answer that agrees counts.
pub(crate) const ARMS: Duration = Duration::from_millis(500);
/// The smallest window the card fits in with room to read: the system's own
/// dialog, which is no part of the window, asks over a smaller one.
const LEAST: Size<Pixels> = size(px(360.), px(320.));

pub(crate) mod in_chat;

type Mark = Box<dyn Fn(&Theme) -> Div>;
type Rows = Box<dyn Fn(&Theme) -> Vec<Div>>;

/// What the user reads before they answer.
pub(crate) struct Question {
    pub(crate) heading: String,
    /// More about it, under the heading.
    pub(crate) note: String,
    /// The square beside the heading.
    pub(crate) mark: Mark,
    /// Who asks: over the rows, or beside the answers without any.
    pub(crate) lead: String,
    /// What an agent passed along, word for word.
    pub(crate) passed: Option<String>,
    /// What it is about, each in a row, in a list that scrolls.
    pub(crate) rows: Option<Rows>,
    /// The first is the one that agrees, the last the one that does not.
    pub(crate) answers: Vec<String>,
    /// Whether Enter agrees at once: only where the user just asked for this,
    /// as they may be typing when any other comes up.
    pub(crate) awaited: bool,
    /// Left alone for this long, it goes away as a no.
    pub(crate) patience: Option<Duration>,
}

fn said(answers: &[String]) -> Vec<&str> {
    answers.iter().map(String::as_str).collect()
}

impl Question {
    pub(crate) fn new(
        icon: &'static str,
        heading: impl Into<String>,
        note: impl Into<String>,
        answers: &[&str],
    ) -> Self {
        Self {
            heading: heading.into(),
            note: note.into(),
            mark: Box::new(move |theme| glyph(icon, theme)),
            lead: String::new(),
            passed: None,
            rows: None,
            answers: answers.iter().map(|&answer| answer.to_owned()).collect(),
            awaited: false,
            patience: None,
        }
    }

    /// Asks over `window`, and gives the answer by its place in `answers`.
    /// The system's dialog asks where the card has no room, or another
    /// question is up, which this one would take the place of.
    pub(crate) fn ask(self, window: &mut Window, cx: &mut App) -> oneshot::Receiver<usize> {
        let room = window.viewport_size();
        let fits = room.width >= LEAST.width && room.height >= LEAST.height;
        // Rows are for the card alone: the system's dialog has no list.
        if self.rows.is_some() || (fits && !window.has_active_prompt()) {
            let id = window.window_handle().window_id();
            let card = cx.new(|cx| Card::new(self, id, cx));
            return Card::over(&card, window, cx);
        }
        let (heading, detail) = (folded(&self.heading, 30), folded(&self.detail(), 34));
        window.prompt(
            PromptLevel::Warning,
            &heading,
            Some(&detail),
            &said(&self.answers),
            cx,
        )
    }

    /// All but the heading, for the system's dialog.
    fn detail(&self) -> String {
        let passed = self.passed.as_ref().map(|passed| format!("With: {passed}"));
        [self.lead.clone(), self.note.clone()]
            .into_iter()
            .chain(passed)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

/// The square with the icon of a question that has no picture.
fn glyph(icon: &str, theme: &Theme) -> Div {
    div()
        .flex_none()
        .size(px(40.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(11.))
        .bg(theme.primary.opacity(0.12))
        .child(
            Icon::default()
                .path(format!("icons/{icon}.svg"))
                .size(px(20.))
                .text_color(theme.primary),
        )
}

struct Card {
    question: Question,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// The answer Enter gives.
    picked: Option<usize>,
    armed: bool,
    /// The window's size as it was last drawn: it is in the middle of that.
    room: Option<Size<Pixels>>,
    /// Drawn in a chat, where the keyboard stays the user's.
    in_chat: bool,
    _arms: Task<()>,
    _patience: Option<Task<()>>,
    _keys: Subscription,
}

impl EventEmitter<PromptResponse> for Card {}

impl Focusable for Card {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Card {
    /// Shows `card` over the whole of `window`.
    fn over(card: &Entity<Self>, window: &mut Window, cx: &mut App) -> oneshot::Receiver<usize> {
        let Question {
            heading, answers, ..
        } = &card.read(cx).question;
        let (heading, answers) = (heading.clone(), answers.clone());
        let card = card.clone();
        // For this one alone: a dialog of a host's own stays as it is.
        cx.set_prompt_builder(move |_, _, _, _, handle, window, cx| {
            handle.with_view(card.clone(), window, cx)
        });
        let answer = window.prompt(PromptLevel::Warning, &heading, None, &said(&answers), cx);
        cx.reset_prompt_builder();
        window.refresh();
        answer
    }

    /// It leaves the chat for the whole window, where it has to show for a
    /// while again before it is agreed to.
    fn leaves_chat(&mut self, cx: &mut Context<Self>) {
        self.in_chat = false;
        self.shows(true, cx);
        cx.notify();
    }

    /// All of it came into sight, or no longer is: only one that stayed there
    /// for [`ARMS`] is agreed to.
    fn shows(&mut self, whole: bool, cx: &Context<Self>) {
        self.armed = false;
        self._arms = match whole {
            true => Self::arms(cx),
            false => Task::ready(()),
        };
    }

    fn arms(cx: &Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ARMS).await;
            let _ = this.update(cx, |this, _| this.armed = true);
        })
    }

    /// `question`, over the window `id`.
    fn new(question: Question, id: WindowId, cx: &mut Context<Self>) -> Self {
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
            if this.read_with(cx, |this, _| this.in_chat).unwrap_or(true) {
                return;
            }
            let back = modifiers.shift;
            if this.update(cx, |this, cx| this.key(key, back, cx)).is_ok() {
                cx.stop_propagation();
            }
        });
        let patience = question.patience.map(|patience| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(patience).await;
                let _ = this.update(cx, |this: &mut Self, cx| this.answer(this.no(), cx));
            })
        });
        Self {
            picked: question.awaited.then_some(0),
            question,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            armed: false,
            room: None,
            in_chat: false,
            _arms: Self::arms(cx),
            _patience: patience,
            _keys: keys,
        }
    }

    fn no(&self) -> usize {
        self.question.answers.len().saturating_sub(1)
    }

    fn answer(&self, answer: usize, cx: &mut Context<Self>) {
        if self.armed || answer == self.no() {
            cx.emit(PromptResponse(answer));
        }
    }

    fn key(&mut self, key: &str, back: bool, cx: &mut Context<Self>) {
        let last = self.no();
        match key {
            "escape" => self.answer(last, cx),
            // The last answer is drawn first, on the left.
            "tab" | "left" | "right" => {
                let left = key == "left" || (key == "tab" && back);
                self.picked = Some(match self.picked {
                    None => last,
                    Some(at) if left => (at + 1) % (last + 1),
                    Some(at) => at.checked_sub(1).unwrap_or(last),
                });
                cx.notify();
            },
            "enter" | "space" => {
                if let Some(picked) = self.picked {
                    self.answer(picked, cx);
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

    fn header(&self, theme: &Theme) -> Div {
        let Question { heading, note, .. } = &self.question;
        div()
            .flex_none()
            .flex()
            .items_start()
            .gap_3()
            .child((self.question.mark)(theme))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(40.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .line_height(relative(1.3))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(heading.clone()),
                    )
                    .when(!note.is_empty(), |words| {
                        words.child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(note.clone()),
                        )
                    }),
            )
    }

    fn lead(&self, theme: &Theme) -> Option<Div> {
        let lead = &self.question.lead;
        (!lead.is_empty()).then(|| {
            div()
                .flex_none()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(lead.clone())
        })
    }

    fn passed(&self, theme: &Theme) -> Option<Div> {
        let passed = self.question.passed.clone()?;
        Some(
            div()
                .flex_none()
                .px_3()
                .py_2()
                .flex()
                .items_start()
                .gap_3()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted.opacity(0.5))
                .text_sm()
                .child(
                    div()
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child("With"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(theme.mono_font_family.clone())
                        .child(passed),
                ),
        )
    }

    /// Everything over the answers: in full, scrolling where the window is
    /// too low for it.
    fn body(&self, theme: &Theme) -> Div {
        let body = div().min_h_0().flex().flex_col().gap_4();
        if let Some(rows) = &self.question.rows {
            return body
                .child(self.header(theme))
                .children(self.lead(theme))
                .child(asks::boxed(rows(theme), &self.scroll, theme));
        }
        body.relative()
            .child(
                div()
                    .id("question-words")
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(self.header(theme))
                    .children(self.passed(theme)),
            )
            .child(
                Scrollbar::vertical(&self.scroll)
                    .id("question-bar")
                    .mode(ScrollbarMode::Always),
            )
    }

    fn button(&self, answer: usize, cx: &Context<Self>) -> Div {
        let button = Button::new(("question-answer", answer))
            .debug_selector(move || format!("question-answer-{answer}"))
            .label(self.question.answers[answer].clone())
            .when(answer == 0, |button| button.primary())
            .on_click(cx.listener(move |this, _, _, cx| this.answer(answer, cx)));
        // The ring of what Enter would press; its room is always there.
        let ring = match self.picked == Some(answer) {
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

impl Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = window.viewport_size();
        let was = self.room.replace(room);
        // Over the window, it moved with that. In a chat its place is watched.
        if !self.in_chat && was.is_some_and(|was| was != room) {
            self.shows(true, cx);
        }
        let theme = cx.theme();
        let in_chat = self.in_chat;
        let card = div()
            .id("question")
            .debug_selector(|| "question".to_owned())
            .role(Role::AlertDialog)
            .aria_label(self.question.heading.clone())
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .map(|card| match (in_chat, self.question.rows.is_some()) {
                (true, _) => card.max_h(in_chat::MOST).p_4().gap_4(),
                (false, true) => card.max_h_full().max_w(px(480.)).p_5().gap_5().shadow_xl(),
                (false, false) => card.max_h_full().max_w(px(440.)).p_5().gap_5().shadow_xl(),
            })
            .child(self.body(theme))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    // The ring's room lies outside the card's column.
                    .m(px(-4.))
                    // In its chat it is plain who asks.
                    .when(self.question.rows.is_none() && !in_chat, |foot| {
                        let lead = self.lead(theme);
                        foot.children(lead.map(|lead| lead.flex_1().min_w_0().pl_1().text_xs()))
                    })
                    .children(
                        (0..self.question.answers.len())
                            .rev()
                            .map(|answer| self.button(answer, cx)),
                    ),
            );
        if in_chat {
            // A press on it is no press on what an agent works in.
            return card
                .occlude()
                .cursor_default()
                .child(crate::browser::cover())
                .into_any_element();
        }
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
            .bg(black().opacity(0.4))
            .font_family(theme.font_family.clone())
            .text_size(theme.font_size)
            .text_color(theme.foreground)
            .child(crate::browser::cover())
            .child(card)
            .into_any_element()
    }
}

/// `text` in lines of at most `most` characters where the system's dialog,
/// gpui's own on Linux, would cut a longer one off: nobody agrees to what
/// they can't read. The others wrap it themselves.
fn folded(text: &str, most: usize) -> String {
    if cfg!(target_os = "linux") {
        fold(text, most)
    } else {
        text.to_owned()
    }
}

fn fold(text: &str, most: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let mut now = String::new();
        for word in line.split_whitespace() {
            let mut word: Vec<char> = word.chars().collect();
            let used = now.chars().count();
            if used > 0 && used + 1 + word.len() > most {
                lines.push(std::mem::take(&mut now));
            } else if used > 0 {
                now.push(' ');
            }
            // A word longer than a line, such as an address.
            while word.len() > most {
                lines.push(word.drain(..most).collect());
            }
            now.extend(word);
        }
        lines.push(now);
    }
    lines.join("\n")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{ARMS, Question, fold},
        futures::channel::oneshot::Receiver,
        gpui_kit::{
            Context, IntoElement, Modifiers, Render, Styled as _, TestAppContext,
            VisualTestContext, Window, div, px, size,
        },
        std::time::Duration,
    };

    struct Page;

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    fn page(cx: &mut TestAppContext) -> &mut VisualTestContext {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| Page);
        cx.simulate_resize(size(px(820.), px(600.)));
        cx
    }

    fn ask(awaited: bool, cx: &mut VisualTestContext) -> Receiver<usize> {
        let question = Question {
            awaited,
            passed: Some("window-34".to_owned()),
            patience: Some(Duration::from_secs(60)),
            ..Question::new("bot", "Keep it?", "In the bar.", &["Yes", "More", "No"])
        };
        let answer = cx.update(|window, cx| question.ask(window, cx));
        cx.run_until_parked();
        answer
    }

    fn arm(cx: &mut VisualTestContext) {
        cx.executor().advance_clock(ARMS);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_click_agrees_only_once_the_question_was_there_to_read(cx: &mut TestAppContext) {
        let cx = page(cx);
        let mut answer = ask(false, cx);
        let yes = cx.debug_bounds("question-answer-0").unwrap().center();
        cx.simulate_click(yes, Modifiers::default());
        assert_eq!(answer.try_recv().unwrap(), None);
        arm(cx);
        cx.simulate_click(yes, Modifiers::default());
        assert_eq!(answer.try_recv().unwrap(), Some(0));
        assert!(!cx.update(|window, _| window.has_active_prompt()));
    }

    #[gpui_kit::test]
    fn enter_gives_the_answer_picked_and_none_before(cx: &mut TestAppContext) {
        let cx = page(cx);
        for (awaited, keys, given) in [
            (false, "enter", None),
            (false, "tab enter", Some(2)),
            (false, "tab tab enter", Some(1)),
            (false, "tab shift-tab enter", Some(0)),
            (false, "escape", Some(2)),
            (true, "enter", Some(0)),
        ] {
            let mut answer = ask(awaited, cx);
            arm(cx);
            cx.simulate_keystrokes(keys);
            assert_eq!(answer.try_recv().unwrap(), given, "{keys}");
            if given.is_none() {
                cx.simulate_keystrokes("escape");
            }
        }
    }

    #[gpui_kit::test]
    fn one_left_alone_is_a_no(cx: &mut TestAppContext) {
        let cx = page(cx);
        let mut answer = ask(false, cx);
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        assert_eq!(answer.try_recv().unwrap(), Some(2));
    }

    #[gpui_kit::test]
    fn the_system_asks_where_the_card_has_no_room(cx: &mut TestAppContext) {
        let cx = page(cx);
        // One that is up keeps its place.
        let mut first = ask(false, cx);
        let _second = ask(false, cx);
        assert!(cx.has_pending_prompt());
        assert_eq!(first.try_recv().unwrap(), None);
        cx.simulate_prompt_answer("No");
        cx.simulate_keystrokes("escape");
        cx.simulate_resize(size(px(640.), px(136.)));
        let _small = ask(false, cx);
        assert!(cx.has_pending_prompt());
        assert!(!cx.update(|window, _| window.has_active_prompt()));
    }

    #[test]
    fn a_question_is_folded_with_nothing_lost() {
        let text = "weather: web requests to api.open-meteo.com\n\nWith: averyveryverylongword";
        let folded = fold(text, 16);
        assert!(
            folded.lines().all(|line| line.chars().count() <= 16),
            "{folded}"
        );
        let words = |text: &str| text.split_whitespace().collect::<String>();
        assert_eq!(words(&folded), words(text));
        assert_eq!(fold("one two", 16), "one two");
    }
}
