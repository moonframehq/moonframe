//! Signing decisions stay in GPUI. No Luau component receives the text,
//! clipboard material, button events or the callback to the provider.
//!
//! The button that approves answers only once the dialog has been up for
//! [`ARMS`]: a click meant for what was there before signs nothing.

#[cfg(not(target_os = "linux"))]
mod clipboard;
#[cfg(target_os = "linux")]
mod linux;

use {
    futures::{
        StreamExt as _,
        channel::mpsc::{UnboundedSender, unbounded},
    },
    gpui_kit::{
        component::{
            ActiveTheme as _,
            button::{Button, ButtonVariants as _},
            scroll::{Scrollbar, ScrollbarMode},
        },
        prelude::FluentBuilder as _,
        *,
    },
    moonframe_env::{Answer, Body, Field, Question, SigningPrompt},
    std::{
        ops::Range,
        sync::{Arc, OnceLock},
        time::{Duration, Instant},
    },
};

static PROMPTS: OnceLock<UnboundedSender<SigningPrompt>> = OnceLock::new();
static COPIES: OnceLock<CopySender> = OnceLock::new();

#[cfg(target_os = "linux")]
type CopySender = std::sync::mpsc::Sender<CopyRequest>;
#[cfg(not(target_os = "linux"))]
type CopySender = UnboundedSender<CopyRequest>;

struct CopyRequest {
    text: String,
    link: Option<Box<dyn FnOnce(bool) + Send>>,
}

/// How long the dialog shows before its approving button answers.
const ARMS: Duration = Duration::from_millis(600);
/// How long what was copied stays on the clipboard.
const CLEARS: Duration = Duration::from_secs(60);

/// What the dialog answers its window with: the place of a button, or that it
/// closed on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Choice {
    Cancel,
    Approve,
    Expired,
}

impl Choice {
    /// The window hands back only the number.
    fn of(place: usize) -> Option<Self> {
        [Self::Cancel, Self::Approve, Self::Expired]
            .into_iter()
            .find(|choice| *choice as usize == place)
    }

    /// An approval counts only while there is time left.
    fn answer(self, late: bool) -> Answer {
        match self {
            Self::Approve if !late => Answer::Approved,
            Self::Cancel => Answer::Cancelled,
            Self::Approve | Self::Expired => Answer::Unanswered,
        }
    }
}

impl From<Choice> for PromptResponse {
    fn from(choice: Choice) -> Self {
        Self(choice as usize)
    }
}

/// Puts `text`, which the user approved copying, on the clipboard, and
/// takes it off after [`CLEARS`] if it is still there.
pub(crate) fn copy(text: String) {
    enqueue(CopyRequest { text, link: None });
}

#[cfg(feature = "chat")]
pub(crate) fn copy_link(text: String, finish: Box<dyn FnOnce(bool) + Send>) {
    enqueue(CopyRequest {
        text,
        link: Some(finish),
    });
}

fn enqueue(request: CopyRequest) {
    let failed = if let Some(sender) = COPIES.get() {
        #[cfg(target_os = "linux")]
        let failed = sender.send(request).err().map(|e| e.0);
        #[cfg(not(target_os = "linux"))]
        let failed = sender.unbounded_send(request).err().map(|e| e.into_inner());
        failed
    } else {
        Some(request)
    };
    if let Some(finish) = failed.and_then(|copy| copy.link) {
        finish(false);
    }
}

/// Takes `text` off GPUI's clipboard after [`CLEARS`] if it is still there.
fn expire(cx: &mut App, text: String) -> Task<()> {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(CLEARS).await;
        cx.update(|cx| {
            let there = cx.read_from_clipboard().and_then(|item| item.text());
            if there.as_deref() == Some(text.as_str()) {
                cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            }
        });
    })
}

/// Links go only through the private worker. What it cannot write otherwise,
/// say without data control or XWayland, comes back for GPUI to copy.
#[cfg(target_os = "linux")]
fn install_copies(cx: &mut App) {
    let (fallback, mut unwritten) = unbounded::<String>();
    let Ok(sender) = linux::start(CLEARS, fallback) else {
        return;
    };
    let _ = COPIES.set(sender);
    cx.spawn(async move |cx| {
        let mut cleanup = None;
        while let Some(text) = unwritten.next().await {
            cleanup.replace(cx.update(|cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                expire(cx, text)
            }));
        }
    })
    .detach();
}

#[cfg(not(target_os = "linux"))]
fn install_copies(cx: &mut App) {
    let (sender, mut copies) = unbounded::<CopyRequest>();
    let _ = COPIES.set(sender);
    cx.spawn(async move |cx| {
        let mut cleanup = None;
        while let Some(CopyRequest { text, link }) = copies.next().await {
            if let Some(finish) = link {
                let copied = cx.update(|cx| clipboard::write(cx, &text));
                finish(copied);
                if !copied {
                    continue;
                }
            } else {
                cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())));
            }
            // Recopying the same text starts a new minute.
            cleanup.replace(cx.update(|cx| expire(cx, text)));
        }
    })
    .detach();
}

pub(crate) fn show(prompt: SigningPrompt) {
    let Some(sender) = PROMPTS.get() else {
        return (prompt.finish)(Answer::Unanswered);
    };
    if let Err(error) = sender.unbounded_send(prompt) {
        (error.into_inner().finish)(Answer::Unanswered);
    }
}

pub(crate) fn install(cx: &mut App) {
    let (sender, mut prompts) = unbounded();
    if PROMPTS.set(sender).is_err() {
        return;
    }
    install_copies(cx);
    cx.spawn(async move |cx| {
        while let Some(SigningPrompt {
            question,
            deadline,
            finish,
        }) = prompts.next().await
        {
            let front = cx.update(|cx| cx.active_window());
            let result = front.and_then(|front| {
                cx.update_window(front, |_, window, cx| {
                    put(question.clone(), deadline, window, cx)
                })
                .ok()
                .flatten()
            });
            // None with no window to ask in, or one that is asking something else.
            let choice = match result {
                Some(answer) => answer.await.ok().and_then(Choice::of),
                None => None,
            };
            let late = Instant::now() >= deadline;
            finish(choice.map_or(Answer::Unanswered, |choice| choice.answer(late)));
        }
    })
    .detach();
}

fn put(
    question: Arc<Question>,
    deadline: Instant,
    window: &mut Window,
    cx: &mut App,
) -> Option<futures::channel::oneshot::Receiver<usize>> {
    if window.has_active_prompt() || Instant::now() >= deadline {
        return None;
    }
    let view = question.clone();
    cx.set_prompt_builder(move |_, _, _, _, handle, window, cx| {
        let dialog = cx.new(|cx| Dialog::new(view.clone(), deadline, cx));
        handle.with_view(dialog, window, cx)
    });
    let answer = window.prompt(
        PromptLevel::Warning,
        question.title,
        None,
        &["Cancel", question.action],
        cx,
    );
    cx.reset_prompt_builder();
    window.refresh();
    Some(answer)
}

const MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "DejaVu Sans Mono"
};

struct Dialog {
    question: Arc<Question>,
    focus: FocusHandle,
    /// Where a commit's rows are scrolled to.
    rows: UniformListScrollHandle,
    /// Where a key's fields are.
    fields: ScrollHandle,
    more: bool,
    armed: bool,
    _arms: Task<()>,
    _expiry: Task<()>,
}

impl EventEmitter<PromptResponse> for Dialog {}

impl Focusable for Dialog {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Dialog {
    fn new(question: Arc<Question>, deadline: Instant, cx: &mut Context<Self>) -> Self {
        Self {
            question,
            focus: cx.focus_handle(),
            rows: UniformListScrollHandle::new(),
            fields: ScrollHandle::new(),
            more: false,
            armed: false,
            _arms: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(ARMS).await;
                let _ = this.update(cx, |this, _| this.armed = true);
            }),
            _expiry: cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(deadline.saturating_duration_since(Instant::now()))
                    .await;
                let _ = this.update(cx, |_, cx| cx.emit(Choice::Expired.into()));
            }),
        }
    }

    /// Whether all of what is approved could be seen: it shows, to its end.
    fn read(&self) -> bool {
        let (shown, ended) = match &self.question.body {
            Body::Commit { .. } => (
                self.rows.0.borrow().base_handle.bounds(),
                self.rows.is_scrolled_to_end() != Some(false),
            ),
            Body::Key(_) => (
                self.fields.bounds(),
                self.fields.offset().y <= px(1.) - self.fields.max_offset().y,
            ),
        };
        ended && shown.size.height >= px(20.)
    }

    fn confirm(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.armed {
            return;
        }
        if !self.read() {
            self.more = true;
            cx.notify();
            return;
        }
        cx.emit(Choice::Approve.into());
    }

    /// A commit's `count` rows, of which only those in view are drawn.
    fn commit(&self, count: usize, cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let scroll = self.rows.0.borrow().base_handle.clone();
        let list = uniform_list(
            "signing-rows",
            count,
            cx.processor(|this, range: Range<usize>, _, _| {
                let Body::Commit { rows, .. } = &this.question.body else {
                    return Vec::new();
                };
                rows[range]
                    .iter()
                    .map(|row| {
                        div()
                            .w(px(640.))
                            .h(px(20.))
                            .px_2()
                            .whitespace_nowrap()
                            .child(row.clone())
                    })
                    .collect()
            }),
        )
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .track_scroll(&self.rows)
        .pb(px(16.))
        .size_full();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted.opacity(0.5))
            .rounded_md()
            .font_family(MONO)
            .text_size(px(13.))
            .line_height(px(20.))
            .child(list)
            .child(Scrollbar::vertical(&scroll).mode(ScrollbarMode::Always))
            .child(Scrollbar::horizontal(&scroll).mode(ScrollbarMode::Always))
    }

    /// What a question about a key names, as short as it is.
    fn key(&self, fields: &[Field], cx: &Context<Self>) -> Div {
        let theme = cx.theme();
        let rows = fields.iter().enumerate().map(|(at, field)| {
            div()
                .px_3()
                .py_2()
                .when(at > 0, |row| row.border_t_1().border_color(theme.border))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(field.label),
                )
                .children(
                    field
                        .values
                        .iter()
                        .map(|value| div().text_sm().child(value.clone())),
                )
        });
        div()
            .relative()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("signing-fields")
                    .max_h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.fields)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.muted.opacity(0.5))
                    .rounded_lg()
                    .children(rows),
            )
            .child(Scrollbar::vertical(&self.fields))
    }

    fn buttons(&self, fits: bool, cx: &Context<Self>) -> Div {
        div()
            .flex_none()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("cancel-signing")
                    .debug_selector(|| "cancel-signing".to_owned())
                    .label("Cancel")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Choice::Cancel.into()))),
            )
            .when(fits, |bar| {
                bar.child(
                    Button::new("confirm-signing")
                        .debug_selector(|| "confirm-signing".to_owned())
                        .label(self.question.action)
                        .primary()
                        .on_click(cx.listener(Self::confirm)),
                )
            })
    }
}

impl Render for Dialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let fits = size.width >= px(460.) && size.height >= px(360.);
        let hint = match (fits, self.more) {
            (false, _) => Some("Enlarge the window to review this request."),
            (true, true) => Some("Scroll to the end to confirm."),
            (true, false) => None,
        };
        let theme = cx.theme();
        let card = div()
            .id("agent-signing-dialog")
            .role(Role::AlertDialog)
            .aria_label(self.question.title)
            .w_full()
            .max_h(px(680.).min(size.height - px(40.)))
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .rounded_xl()
            // Else it runs into the dimmed page where that is dark as well.
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .shadow_xl()
            .child(
                div()
                    .flex_none()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.question.title),
            )
            .child(div().flex_none().text_sm().child(self.question.note));
        let card = match &self.question.body {
            Body::Commit { rows, .. } => card
                .h_full()
                .max_w(px(740.))
                .child(self.commit(rows.len(), cx)),
            Body::Key(fields) => card.max_w(px(480.)).child(self.key(fields, cx)),
        };
        let card = card
            .children(hint.map(|hint| div().flex_none().text_sm().child(hint)))
            .child(self.buttons(fits, cx));
        div()
            .track_focus(&self.focus)
            .size_full()
            .occlude()
            .cursor_default()
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.emit(Choice::Cancel.into());
                }
                cx.stop_propagation();
            }))
            .p_5()
            .flex()
            .items_center()
            .justify_center()
            .bg(black().opacity(0.5))
            .font_family(theme.font_family.clone())
            .text_size(px(15.))
            .text_color(theme.foreground)
            .child(crate::browser::cover())
            .child(card)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::{Body, Choice, Field, Question, put},
        gpui_kit::{
            Context, IntoElement, Modifiers, Render, ScrollDelta, ScrollEvent, Styled as _,
            TestAppContext, Window, div, point, px, size,
        },
        std::{
            sync::Arc,
            time::{Duration, Instant},
        },
    };

    struct Page;

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    #[gpui_kit::test]
    fn fields_out_of_sight_must_be_scrolled_to_before_they_are_approved(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| Page);
        cx.simulate_resize(size(px(820.), px(500.)));
        let question = Arc::new(Question {
            title: "GPG key for agents",
            note: "Check who gets it.",
            action: "Save permissions",
            body: Body::Key(vec![Field {
                label: "Agents",
                values: vec!["codex".to_owned(); 100],
            }]),
        });
        let mut answer = cx
            .update(|window, cx| {
                let deadline = Instant::now() + Duration::from_secs(180);
                put(question, deadline, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        cx.executor().advance_clock(super::ARMS);
        cx.run_until_parked();
        let at = cx.debug_bounds("confirm-signing").unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        assert!(answer.try_recv().unwrap().is_none());
        cx.simulate_event(ScrollEvent {
            position: point(px(410.), px(250.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-30000.))),
            ..ScrollEvent::default()
        });
        cx.run_until_parked();
        let at = cx.debug_bounds("confirm-signing").unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        assert_eq!(answer.try_recv().unwrap(), Some(Choice::Approve as usize));
    }

    #[gpui_kit::test]
    fn a_dialog_that_expires_is_not_a_cancel(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| Page);
        let question = Arc::new(Question {
            title: "GPG key for agents",
            note: "Check who gets it.",
            action: "Save permissions",
            body: Body::Key(Vec::new()),
        });
        let left = Duration::from_secs(180);
        let mut answer = cx
            .update(|window, cx| put(question, Instant::now() + left, window, cx))
            .unwrap();
        cx.run_until_parked();
        assert!(answer.try_recv().unwrap().is_none());
        cx.executor().advance_clock(left);
        cx.run_until_parked();
        assert_eq!(answer.try_recv().unwrap(), Some(Choice::Expired as usize));
    }

    #[gpui_kit::test]
    fn a_native_click_is_required_and_long_reviews_must_reach_the_end(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| Page);
        cx.simulate_resize(size(px(820.), px(700.)));
        for count in [80, 3, 100] {
            let question = Arc::new(Question {
                title: "Review Git commit",
                note: "Check every byte.",
                action: "Sign this commit",
                body: Body::Commit {
                    id: 1,
                    rows: vec!["commit row".to_owned(); count],
                },
            });
            let mut answer = cx
                .update(|window, cx| {
                    put(
                        question,
                        Instant::now() + Duration::from_secs(180),
                        window,
                        cx,
                    )
                })
                .unwrap();
            cx.run_until_parked();
            cx.simulate_keystrokes("enter");
            assert!(answer.try_recv().unwrap().is_none());
            let at = cx.debug_bounds("confirm-signing").unwrap().center();
            // A click that was on its way before the dialog showed.
            cx.simulate_click(at, Modifiers::default());
            cx.run_until_parked();
            assert!(answer.try_recv().unwrap().is_none());
            cx.executor().advance_clock(super::ARMS);
            cx.run_until_parked();
            cx.simulate_click(at, Modifiers::default());
            cx.run_until_parked();
            if count > 3 {
                assert!(answer.try_recv().unwrap().is_none());
                if count == 80 {
                    let cancel = cx.debug_bounds("cancel-signing").unwrap().center();
                    cx.simulate_click(cancel, Modifiers::default());
                    cx.run_until_parked();
                    assert_eq!(answer.try_recv().unwrap(), Some(Choice::Cancel as usize));
                    continue;
                }
                cx.simulate_event(ScrollEvent {
                    position: point(px(400.), px(300.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-3000.))),
                    ..ScrollEvent::default()
                });
                cx.run_until_parked();
                let confirm = cx.debug_bounds("confirm-signing").unwrap().center();
                cx.simulate_click(confirm, Modifiers::default());
                cx.run_until_parked();
            }
            assert_eq!(answer.try_recv().unwrap(), Some(Choice::Approve as usize));
        }
    }
}
