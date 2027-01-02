//! An agent's question in its own chat, above the message box, while that
//! chat shows: the user reads it where they talk with the agent, and the
//! rest of the window stays theirs to use.
//!
//! The app tells the shell of it as `app.question`, and the shell gives it a
//! place, a `ui.view` named [`VIEW`] (`use "app-question"`). The card there is
//! the app's own: no mod draws it, hears of its answer or can press it. Only
//! the shell's place shows it, above all a mod can draw. After each frame that
//! drew the app it is looked for: where all of it does not show, as the user
//! went to another chat, it goes over the window.

use {
    super::{Card, Question},
    crate::{
        app::MoonframeApp,
        hosted::{HostView, Registry, ViewInit},
    },
    futures::channel::oneshot,
    gpui_kit::*,
    moonframe_core::{Data, SHELL, agent_mod},
    std::{cell::Cell, collections::HashMap, rc::Rc},
};

/// The name the shell places it by.
const VIEW: &str = "app-question";
/// The key of `app` that tells the shell.
const KEY: &str = "question";
/// How tall the card may be there: more scrolls inside it.
pub(super) const MOST: Pixels = px(340.);
/// The narrowest place it can be read and answered in.
const LEAST: Pixels = px(260.);
/// The room it is given until a frame has measured it.
const FIRST: Pixels = px(150.);
/// How many frames in a row may go without it: a layout settles in a few,
/// and a pane slides in within these.
const MISSES: u32 = 30;

/// The questions in chats, one a window at most.
#[derive(Default)]
struct Waiting(HashMap<WindowId, Rc<Asked>>);

impl Global for Waiting {}

struct Asked {
    /// The window of the chat whose agent asks.
    who: String,
    card: Entity<Card>,
    app: WeakEntity<MoonframeApp>,
    height: Cell<Pixels>,
    /// Where all of it was drawn since the app last was.
    whole: Cell<Option<Bounds<Pixels>>>,
    /// Where it was as the card was told that it shows.
    shows: Cell<Option<Bounds<Pixels>>>,
    missed: Cell<u32>,
    /// It went over the window, where it stays.
    over: Cell<bool>,
    tell: Cell<Option<oneshot::Sender<usize>>>,
    _events: [Subscription; 2],
}

fn asked(id: WindowId, cx: &App) -> Option<Rc<Asked>> {
    cx.try_global::<Waiting>()?.0.get(&id).cloned()
}

fn told(who: &str, height: Pixels) -> Data {
    let height = f64::from(f32::from(height));
    Data::map([("window", who.into()), ("height", height.into())])
}

impl Question {
    /// Asks for the agent of the chat that writes the window `who`, in that
    /// chat while the shell shows it, and else as [`Question::ask`] does.
    #[cfg_attr(not(any(feature = "acp", feature = "chat")), allow(dead_code))]
    pub(crate) fn ask_in_chat(
        self,
        who: &str,
        app: &mut MoonframeApp,
        window: &mut Window,
        cx: &mut Context<MoonframeApp>,
    ) -> oneshot::Receiver<usize> {
        let id = window.window_handle().window_id();
        if who.is_empty() || window.has_active_prompt() || asked(id, cx).is_some() {
            return self.ask(window, cx);
        }
        // No view took notice, so none shows it.
        if app.workspace.set_host(KEY, told(who, FIRST)) == 0 {
            app.workspace.set_host(KEY, Data::Nil);
            return self.ask(window, cx);
        }
        let card = cx.new(|cx| {
            let mut card = Card::new(self, id, cx);
            card.in_chat = true;
            card.shows(false, cx);
            card
        });
        let answered = cx.subscribe(&card, move |app, _, PromptResponse(answer), cx| {
            let Some(asked) = cx.default_global::<Waiting>().0.remove(&id) else {
                return;
            };
            if let Some(tell) = asked.tell.take() {
                let _ = tell.send(*answer);
            }
            app.workspace.set_host(KEY, Data::Nil);
            cx.notify();
        });
        // With the window goes whoever could answer.
        let closed = cx.on_release(move |_, cx| {
            cx.default_global::<Waiting>().0.remove(&id);
        });
        let (tell, answer) = oneshot::channel();
        let asked = Asked {
            who: who.to_owned(),
            card,
            app: cx.weak_entity(),
            height: Cell::new(FIRST),
            whole: Cell::default(),
            shows: Cell::default(),
            missed: Cell::default(),
            over: Cell::default(),
            tell: Cell::new(Some(tell)),
            _events: [answered, closed],
        };
        cx.default_global::<Waiting>().0.insert(id, Rc::new(asked));
        cx.notify();
        answer
    }
}

/// Looks, once the frame being drawn is done, whether it showed the question.
pub(crate) fn watch(window: &Window, cx: &mut Context<MoonframeApp>) {
    let Some(asked) = asked(window.window_handle().window_id(), cx) else {
        return;
    };
    if asked.over.get() {
        return;
    }
    asked.whole.set(None);
    cx.defer_in(window, move |app, window, cx| {
        if asked.over.get() {
            return;
        }
        // Another prompt is over the window, which draws again without it.
        if window.has_active_prompt() {
            asked.tell_card(None, cx);
            return;
        }
        let whole = asked.whole.get();
        asked.tell_card(whole, cx);
        if whole.is_some() {
            asked.missed.set(0);
            return;
        }
        asked.missed.set(asked.missed.get() + 1);
        if asked.missed.get() < MISSES {
            cx.notify();
            return;
        }
        asked.over.set(true);
        app.workspace.set_host(KEY, Data::Nil);
        asked.card.update(cx, |card, cx| card.leaves_chat(cx));
        // Its answer comes from the card, as it would have in the chat.
        drop(Card::over(&asked.card, window, cx));
        cx.notify();
    });
}

pub(crate) fn register(views: &mut Registry) {
    views.insert(VIEW, |init: &ViewInit, _, _| Place {
        // A window an agent wrote could show it under words of its own.
        shell: agent_mod(init.owner()) == SHELL,
        who: window_of(init.props()),
    });
}

fn window_of(props: &Data) -> String {
    let window = props.get("window").and_then(Data::as_str);
    window.unwrap_or_default().to_owned()
}

/// Where the shell puts the question.
struct Place {
    shell: bool,
    who: String,
}

impl HostView for Place {
    fn set_props(&mut self, props: &Data, _: &mut Context<Self>) {
        self.who = window_of(props);
    }
}

impl Render for Place {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let place = div().relative().size_full();
        let asked = asked(window.window_handle().window_id(), cx);
        let Some(asked) =
            asked.filter(|asked| self.shell && asked.who == self.who && !asked.over.get())
        else {
            return place;
        };
        let card = asked.card.clone();
        let measure = canvas(
            move |bounds, window, cx| asked.drawn(bounds, window, cx),
            |_, (), _, _| {},
        );
        // As tall as it needs, whatever its place is yet.
        place.child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                // Over every layer of a mod's: none hides what it asks and
                // leaves its buttons.
                .child(deferred(card).with_priority(crate::render::QUESTION_LAYER))
                .child(measure.absolute().top_0().left_0().size_full()),
        )
    }
}

impl Asked {
    /// The card was laid out at `bounds`: notes whether all of it shows, and
    /// asks for the room it needs.
    fn drawn(self: &Rc<Self>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let height = bounds.size.height.ceil();
        if height != self.height.get() {
            self.height.set(height);
            let asked = self.clone();
            window.defer(cx, move |_, cx| {
                let _ = asked.app.update(cx, |app, cx| {
                    if !asked.over.get() && asked.tell_waits() {
                        app.workspace.set_host(KEY, told(&asked.who, height));
                        cx.notify();
                    }
                });
            });
            return;
        }
        let shown = bounds.intersect(&window.content_mask().bounds).size;
        let whole = |shown: Pixels, all: Pixels| all - shown < px(1.);
        let shows = shown.width >= LEAST
            && whole(shown.width, bounds.size.width)
            && whole(shown.height, bounds.size.height);
        self.whole.set(shows.then_some(bounds));
    }

    /// Tells the card once that it came into sight, moved under the pointer
    /// or went.
    fn tell_card(&self, whole: Option<Bounds<Pixels>>, cx: &mut App) {
        let stays = match (self.shows.get(), whole) {
            (None, None) => true,
            (Some(was), Some(is)) => {
                let moved = is.origin - was.origin;
                moved.x.abs() <= px(1.) && moved.y.abs() <= px(1.) && is.size == was.size
            },
            _ => false,
        };
        if stays {
            return;
        }
        self.shows.set(whole);
        self.card
            .update(cx, |card, cx| card.shows(whole.is_some(), cx));
    }

    /// Whether nobody answered yet.
    fn tell_waits(&self) -> bool {
        let tell = self.tell.take();
        let waits = tell.is_some();
        self.tell.set(tell);
        waits
    }
}

/// Answers the question in the chat of `window` as the user would, with a no:
/// for the end-to-end tests, built where they are.
#[cfg(all(test, unix, feature = "markdown"))]
pub(crate) fn refuse(window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    if let Some(asked) = asked(id, cx) {
        asked.card.update(cx, |card, cx| card.answer(card.no(), cx));
    }
}
