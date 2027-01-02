//! What agents said to each other: a table of every message, the chat one
//! belongs to as a sequence, the filters, and a bar that plays the day again.
//!
//! It runs no code of its owner's while it plays, and draws only when the
//! playhead moved by a visible step or a message came in. Hidden, it draws and
//! plays nothing.

// keep-sorted start
mod filters;
mod flow;
mod list;
mod look;
mod replay;
mod sequence;
// keep-sorted end

use {
    crate::{
        flow::Flow,
        talk::{self, GROUPS, Group, Rows, Sequence, Shown, Talk},
    },
    gpui_kit::{component::ActiveTheme as _, prelude::FluentBuilder as _, *},
    look::Look,
    moonkit_agent_talk::{Replay, UnixMillis},
    std::{
        cell::Cell,
        rc::Rc,
        sync::Arc,
        time::{Duration, Instant},
    },
};

/// How many bars the timeline has: ten minutes each, over a day.
const BARS: usize = 144;
/// How long a message takes to come in, while it plays.
const ARRIVE: Duration = Duration::from_millis(320);
/// The playhead draws again once it moved this many pixels.
const STEP: f64 = 0.5;
/// And at least and at most this often, while it plays.
const FRAME: Duration = Duration::from_millis(8);
const REST: Duration = Duration::from_millis(250);
/// A view that was hidden goes on from where it was, not from where it would
/// be by now.
const LAPSE: Duration = Duration::from_millis(500);
/// Under this width there is no room for the sequence.
const BOTH: f32 = 760.0;

/// What its owner may want to keep or show.
#[derive(Clone, Debug, PartialEq)]
pub enum TalkEvent {
    /// The filters, as the user left them.
    Shown(Shown),
}

/// All that is worked out from a [`Talk`] and the filters, off the UI thread.
struct Made {
    talk: Arc<Talk>,
    rows: Rows,
    replay: Replay,
    bars: Vec<Vec<usize>>,
    /// The busiest bar.
    most: usize,
    look: Look,
    /// Who sends to whom, instead of the list.
    flow: Option<Arc<Flow>>,
}

impl Made {
    fn new(talk: Arc<Talk>, flow: Option<Arc<Flow>>, shown: Shown, skip: bool) -> Self {
        // The filters are the list's.
        let shown = if flow.is_some() {
            Shown::default()
        } else {
            shown
        };
        let rows = Rows::new(&talk, shown);
        let bars = talk::tally(&talk, &rows, BARS);
        Self {
            replay: talk::replay(&talk, &rows, skip),
            most: bars.iter().map(|bar| bar.iter().sum()).max().unwrap_or(0),
            look: Look::new(&talk),
            bars,
            rows,
            flow,
            talk,
        }
    }
}

pub struct TalkView {
    /// The last it was given, which `made` may not show yet.
    talk: Arc<Talk>,
    flow: Option<Arc<Flow>>,
    made: Arc<Made>,
    /// What moves in the flow, and the node picked there.
    stage: flow::Stage,
    making: Option<Task<()>>,
    /// It was given something to show.
    given: bool,
    shown: Shown,
    /// Quiet hours pass in a moment.
    skip: bool,
    speed: u32,
    /// Milliseconds since 1970; none for now.
    at: Option<i64>,
    /// How long it has played by the last frame, while it plays.
    playing: Option<(Duration, Instant)>,
    /// Wakes it for the next step.
    timer: Option<Task<()>>,
    /// How many rows were shown last, and when the last of them came.
    said: usize,
    arrived: Option<Instant>,
    /// The message picked, by its id.
    picked: Option<Arc<str>>,
    /// The row the sequence is about: the one picked, or the last.
    subject: Option<usize>,
    sequence: Arc<Sequence>,
    /// How many of its steps were shown last.
    steps: usize,
    list: UniformListScrollHandle,
    down: UniformListScrollHandle,
    track: Rc<Cell<Bounds<Pixels>>>,
    scrubbing: bool,
    size: Rc<Cell<Size<Pixels>>>,
    focus: FocusHandle,
}

impl EventEmitter<TalkEvent> for TalkView {}

impl TalkView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            talk: Arc::default(),
            flow: None,
            made: Arc::new(Made::new(Arc::default(), None, Shown::default(), true)),
            stage: flow::Stage::default(),
            making: None,
            given: false,
            shown: Shown::default(),
            skip: true,
            speed: 1,
            at: None,
            playing: None,
            timer: None,
            said: 0,
            arrived: None,
            picked: None,
            subject: None,
            sequence: Arc::default(),
            steps: 0,
            list: UniformListScrollHandle::new(),
            down: UniformListScrollHandle::new(),
            track: Rc::default(),
            scrubbing: false,
            size: Rc::default(),
            focus: cx.focus_handle(),
        }
    }

    /// Shows `talk`. The moment, the pick and the filters stay.
    pub fn set_talk(&mut self, talk: Arc<Talk>, cx: &mut Context<Self>) {
        self.given = true;
        self.talk = talk;
        self.flow = None;
        self.make(cx);
    }

    /// Shows `flow` instead of a list. The moment and the pick stay.
    pub fn set_flow(&mut self, flow: Arc<Flow>, cx: &mut Context<Self>) {
        self.given = true;
        self.talk = Arc::clone(&flow.talk);
        self.flow = Some(flow);
        self.make(cx);
    }

    /// What it shows by now.
    pub fn talk(&self) -> &Arc<Talk> {
        &self.made.talk
    }

    pub fn shown(&self) -> Shown {
        self.shown
    }

    pub fn set_shown(&mut self, shown: Shown, cx: &mut Context<Self>) {
        if self.shown != shown {
            self.shown = shown;
            self.make(cx);
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Whether a light is on its way in a flow.
    pub fn is_moving(&self) -> bool {
        self.stage.lit()
    }

    /// Plays from the playhead, or from the start when it is at the end.
    pub fn play(&mut self, on: bool, cx: &mut Context<Self>) {
        self.playing = on.then(|| {
            let played = self.at.map_or(Duration::ZERO, |at| {
                self.made.replay.played_at(UnixMillis(at))
            });
            self.at = Some(self.made.replay.time_at(played).0);
            (played, Instant::now())
        });
        self.timer = None;
        self.follow(cx);
    }

    /// Goes back to now.
    pub fn live(&mut self, cx: &mut Context<Self>) {
        self.playing = None;
        self.timer = None;
        self.at = None;
        self.follow(cx);
    }

    /// Puts the playhead at `at`, in milliseconds since 1970.
    pub fn seek(&mut self, at: i64, cx: &mut Context<Self>) {
        let talk = &self.made.talk;
        if at >= talk.at {
            return self.live(cx);
        }
        self.playing = None;
        self.timer = None;
        self.at = Some(at.max(talk.from));
        self.follow(cx);
    }

    /// Works out what shows, off the UI thread; what is there stays meanwhile.
    fn make(&mut self, cx: &mut Context<Self>) {
        let (talk, shown, skip) = (Arc::clone(&self.talk), self.shown, self.skip);
        let flow = self.flow.clone();
        let made = cx.background_spawn(async move { Made::new(talk, flow, shown, skip) });
        // Another one asked for meanwhile drops this task.
        self.making = Some(cx.spawn(async move |view, cx| {
            let made = made.await;
            let _ = view.update(cx, |view, cx| {
                let reading = view.reading();
                view.making = None;
                view.stage.change(&view.made, &made, view.at.is_none(), cx);
                view.made = Arc::new(made);
                // Not a day that began before the playhead's.
                view.at = view.at.map(|at| at.max(view.made.talk.from));
                if let (Some((played, _)), Some(at)) = (&mut view.playing, view.at) {
                    *played = view.made.replay.played_at(UnixMillis(at));
                }
                view.said = view.made.rows.said(&view.made.talk, view.moment());
                view.sequence = Arc::default();
                view.follow(cx);
                view.read_on(reading);
            });
        }));
        cx.notify();
    }

    fn moment(&self) -> i64 {
        self.at.unwrap_or(self.made.talk.at)
    }

    /// The first message in sight and how far it is scrolled off, once the
    /// user has left the newest.
    fn reading(&self) -> Option<(Arc<str>, f32)> {
        let past = -f32::from(self.list.0.borrow().base_handle.offset().y);
        if past <= 0.0 {
            return None;
        }
        let row = self.said.checked_sub((past / list::ROW) as usize + 1)?;
        let line = self.made.rows.rows.get(row)?.first();
        Some((Arc::clone(&self.made.talk.lines[line].id), past % list::ROW))
    }

    /// Keeps that message where it was, as others come in over it.
    fn read_on(&self, reading: Option<(Arc<str>, f32)>) {
        let Some((id, off)) = reading else {
            return;
        };
        let (talk, rows) = (&self.made.talk, &self.made.rows.rows);
        let at = rows.iter().position(|row| talk.lines[row.first()].id == id);
        let above = at.and_then(|at| self.said.checked_sub(at + 1));
        let past = above.map_or(0.0, |above| above as f32 * list::ROW + off);
        let handle = &self.list.0.borrow().base_handle;
        handle.set_offset(point(handle.offset().x, px(-past)));
    }

    /// The row of the message picked, unless a filter hides it.
    fn picked_row(&self) -> Option<usize> {
        let picked = self.picked.as_ref()?;
        let talk = &self.made.talk;
        let holds = |row: &talk::Row| row.lines.iter().any(|at| talk.lines[*at].id == *picked);
        self.made.rows.rows.iter().position(holds)
    }

    /// The last row that is more than an agent's own business.
    fn last_told(&self) -> Option<usize> {
        let (talk, rows) = (&self.made.talk, &self.made.rows.rows);
        let shown = &rows[..self.said.min(rows.len())];
        let tells = |row: &talk::Row| {
            let group = talk.lines[row.first()].kind.group();
            !matches!(group, Group::Own | Group::Shared)
        };
        let last = shown.iter().rposition(tells);
        last.or_else(|| shown.len().checked_sub(1))
    }

    /// Brings all that hangs on the moment up to it.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let made = Arc::clone(&self.made);
        let said = made.rows.said(&made.talk, self.moment());
        if let Some(flow) = &made.flow {
            if self.playing.is_some() && !cx.reduce_motion() {
                self.stage.play(flow, self.said..said);
            }
            self.said = said;
            return cx.notify();
        }
        if self.playing.is_some() && said > self.said && !cx.reduce_motion() {
            self.arrived = Some(Instant::now());
        }
        let reading = self.reading();
        self.said = said;
        self.read_on(reading);
        let picked = self.picked_row();
        let subject = picked.or_else(|| self.last_told());
        self.subject = subject;
        let chat = subject.map(|row| {
            let line = made.rows.rows[row].first();
            made.talk.chat_of(&made.talk.lines[line])
        });
        match chat {
            Some(chat) if self.sequence.chat != chat || self.sequence.steps.is_empty() => {
                self.sequence = Arc::new(Sequence::new(&made.talk, &made.rows, chat));
                self.steps = 0;
            },
            Some(_) => {},
            None => self.sequence = Arc::default(),
        }
        let steps = self.sequence.steps.partition_point(|row| *row < said);
        if self.steps != steps {
            self.steps = steps;
            let step = picked.and_then(|row| self.sequence.steps.binary_search(&row).ok());
            match step {
                Some(step) => self.down.scroll_to_item(step, ScrollStrategy::Center),
                None => self
                    .down
                    .scroll_to_item(steps.saturating_sub(1), ScrollStrategy::Bottom),
            }
        }
        cx.notify();
    }

    fn pick(&mut self, row: usize, cx: &mut Context<Self>) {
        let line = self.made.rows.rows.get(row).map(talk::Row::first);
        let id = line.map(|line| Arc::clone(&self.made.talk.lines[line].id));
        self.picked = if self.picked == id {
            None
        } else {
            id
        };
        // Its step may be out of sight in a sequence that stays.
        self.steps = usize::MAX;
        self.follow(cx);
    }

    fn change(&mut self, change: impl FnOnce(&mut Shown), cx: &mut Context<Self>) {
        let mut shown = self.shown;
        change(&mut shown);
        self.set_shown(shown, cx);
        cx.emit(TalkEvent::Shown(shown));
    }

    fn set_skip(&mut self, skip: bool, cx: &mut Context<Self>) {
        self.skip = skip;
        self.make(cx);
    }

    fn set_speed(&mut self, speed: u32, cx: &mut Context<Self>) {
        self.speed = speed;
        self.timer = None;
        cx.notify();
    }

    /// Moves the playhead by the time since the last frame, and has the next
    /// one drawn when there is something new to see. Called as it draws, so a
    /// view no one sees stays where it is.
    fn advance(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some((played, ticked)) = &mut self.playing else {
            return;
        };
        *played += ticked.elapsed().min(LAPSE) * self.speed;
        *ticked = Instant::now();
        let played = *played;
        if played >= self.made.replay.length() {
            self.playing = None;
            self.timer = None;
            self.at = None;
            return self.follow(cx);
        }
        let at = self.made.replay.time_at(played).0;
        self.at = Some(at);
        if self.made.rows.said(&self.made.talk, at) != self.said {
            self.follow(cx);
        }
        let wait = self.wait(played);
        if wait <= FRAME {
            return window.request_animation_frame();
        }
        if self.timer.is_none() {
            self.timer = Some(cx.spawn(async move |view, cx| {
                cx.background_executor().timer(wait).await;
                let _ = view.update(cx, |view, cx| {
                    view.timer = None;
                    cx.notify();
                });
            }));
        }
    }

    /// How long until the playhead is a step further, or a message comes in.
    fn wait(&self, played: Duration) -> Duration {
        let (talk, replay) = (&self.made.talk, &self.made.replay);
        let wide = f64::from(f32::from(self.track.get().size.width)).max(1.0);
        let pixel = (talk.at - talk.from).max(1) as f64 / wide;
        let now = replay.time_at(played).0;
        let there = replay.played_at(UnixMillis(now + (pixel * STEP) as i64));
        let next = self.made.rows.rows.get(self.said);
        let next = next.map(|row| talk.lines[row.first()].at);
        let next = next.map_or(there, |at| replay.played_at(UnixMillis(at)));
        let wait = there.min(next).saturating_sub(played) / self.speed;
        wait.clamp(Duration::ZERO, REST)
    }

    /// How far the last message is on its way in, 0 to 1.
    fn arrival(&self) -> f32 {
        self.arrived.map_or(1.0, |since| {
            let part = since.elapsed().as_secs_f32() / ARRIVE.as_secs_f32();
            1.0 - (1.0 - part.min(1.0)).powi(3)
        })
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "space" => self.play(!self.is_playing(), cx),
            // From message to message.
            "left" => {
                let at = self.made.rows.before(&self.made.talk, self.said);
                self.seek(at.unwrap_or(self.made.talk.from), cx);
            },
            "right" => match self.made.rows.rows.get(self.said) {
                Some(row) => self.seek(self.made.talk.lines[row.first()].at, cx),
                None => self.live(cx),
            },
            "home" => self.seek(self.made.talk.from, cx),
            "end" => self.live(cx),
            "escape" if self.stage.unpick() => cx.notify(),
            "escape" if self.picked.is_some() => {
                self.picked = None;
                self.follow(cx);
            },
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Focusable for TalkView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TalkView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.advance(window, cx);
        if self.arrived.is_some_and(|since| since.elapsed() >= ARRIVE) {
            self.arrived = None;
        }
        if self.arrived.is_some() {
            window.request_animation_frame();
        }
        if self.stage.moves() {
            window.request_animation_frame();
        }
        let theme = cx.theme();
        let wide = f32::from(self.size.get().width);
        // Its own size is known once it was drawn, and then draws again.
        let measure = canvas(
            {
                let (kept, view) = (self.size.clone(), cx.entity().downgrade());
                move |bounds, _, cx| {
                    let before = kept.replace(bounds.size);
                    if (before.width >= px(BOTH)) != (bounds.size.width >= px(BOTH)) {
                        cx.defer(move |cx| {
                            let _ = view.update(cx, |_, cx| cx.notify());
                        });
                    }
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        div()
            .id("agent-talk")
            .debug_selector(|| "agent-talk".into())
            .key_context("AgentTalk")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_sm()
            .text_color(theme.foreground)
            .on_key_down(cx.listener(Self::key))
            .child(measure)
            .map(|view| match self.made.flow.clone() {
                Some(flow) => view.child(flow::body(self, &flow, cx)),
                None => view.child(filters::bar(self, cx)).child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .child(list::table(self, cx))
                        .when(wide >= BOTH, |body| {
                            body.child(sequence::panel(self, window, cx))
                        }),
                ),
            })
            .child(replay::bar(self, cx))
    }
}
