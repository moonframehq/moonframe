//! The GPUI view: the map over its timeline. It owns what moves by the frame
//! (the camera, the playhead, what the pointer is over), and tells its owner
//! what to show beside it as a [`MapEvent`], a few times a second at most
//! while it plays. It draws only when something in it changed, and what changes
//! fades from one to the other ([`looks`]).

// keep-sorted start
mod curve;
mod film;
mod input;
mod looks;
mod paint;
mod scene;
mod stage;
mod talk;
// keep-sorted end

pub use {
    film::{Film, draw},
    talk::{TalkEvent, TalkView},
};

use {
    crate::{
        board::{Board, Group},
        find::{Find, Found},
        layout::{self, Before},
        summary::{self, Detail, Summary},
        time,
    },
    gpui_kit::{component::ActiveTheme as _, *},
    input::Gesture,
    stage::{Ink, Stage},
    std::{
        cell::Cell,
        collections::HashMap,
        rc::Rc,
        sync::Arc,
        time::{Duration, Instant},
    },
};

const DAY: i64 = 86_400;
/// How many times faster than usual it may play.
const SPEEDS: std::ops::RangeInclusive<f64> = 0.1..=50.0;
/// How long bubbles take to their places in another grouping.
const EASE: Duration = Duration::from_millis(420);
/// How often the owner hears of a playhead that moves.
const TELL: Duration = Duration::from_millis(200);
/// The timeline's height, and how many bars it has.
const TRACK: f32 = 96.0;
const BARS: usize = 144;
/// This close to the end, the playhead is let go on now.
const NEAR: i64 = 300;
/// Projects with a color of their own; the others share the last.
pub const COLORS: usize = 8;

/// Hues of the projects, for dark themes and for light ones.
const DARK: [u32; COLORS] = [
    0x5f_b4_ee, 0xa7_8b_fa, 0x62_c8_96, 0xe8_b4_45, 0xe8_74_7c, 0xe8_96_4a, 0x5c_c8_c8, 0xd4_8a_d6,
];
const LIGHT: [u32; COLORS] = [
    0x02_74_bd, 0x6d_3f_dc, 0x05_87_5a, 0xa8_78_04, 0xcf_2a_4b, 0xcc_5a_0c, 0x0b_80_86, 0xa0_3a_a6,
];

pub enum MapEvent {
    /// What to show beside the map now.
    Now(Box<Now>),
    /// The session picked, or none.
    Selected(Option<String>),
    /// It plays, or stopped by itself or a drag.
    Playing(bool),
}

/// The moment the playhead is at.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub board: Arc<Board>,
    /// Milliseconds since 1970.
    pub at: i64,
    pub live: bool,
    pub summary: Summary,
    pub detail: Option<Detail>,
    /// What the search found, while there is one.
    pub found: Option<Found>,
    /// Each session's color, as `#rrggbb`, by its project.
    pub colors: HashMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) zoom: f32,
}

pub struct AgentMapView {
    /// What a frame is drawn from.
    stage: Stage,
    /// Counts layouts asked for: only the last one is taken.
    asked: usize,
    laying_out: Option<Task<()>>,
    /// A board little different that came while it plays: taken once it stops,
    /// so that nothing moves about under the playhead.
    waiting: Option<Arc<Board>>,
    ticked: Instant,
    /// The last frame.
    framed: Instant,
    told: Instant,
    /// It shows all there is, until the user moves it.
    fitted: bool,
    gesture: Option<Gesture>,
    pointer: Point<Pixels>,
    map: Rc<Cell<Bounds<Pixels>>>,
    track: Rc<Cell<Bounds<Pixels>>>,
    focus: FocusHandle,
}

impl EventEmitter<MapEvent> for AgentMapView {}

impl AgentMapView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let now = Instant::now();
        Self {
            stage: Stage::default(),
            asked: 0,
            laying_out: None,
            waiting: None,
            ticked: now,
            framed: now,
            told: now,
            fitted: true,
            gesture: None,
            pointer: Point::default(),
            map: Rc::default(),
            track: Rc::default(),
            focus: cx.focus_handle(),
        }
    }

    pub fn set_board(&mut self, board: Arc<Board>, cx: &mut Context<Self>) {
        // Many more at once are those of other computers, which come a moment
        // after the ones here: they are worth the move.
        let few = board.agents.len() * 4 <= self.stage.board.agents.len() * 5;
        if self.stage.playing && few {
            self.waiting = Some(board);
            return;
        }
        // One that waited is older than this.
        self.waiting = None;
        // What each was drawn at, by id, as indexes are another board's.
        let was = self.stage.layout.before(&self.stage.board);
        let drawn = self.stage.drawn();
        // The playhead stays at its moment, unless that fell off the start.
        self.stage.at = self.stage.at.map(|at| at.max(board.from));
        self.stage.layout = Arc::new(self.stage.layout.moved(&self.stage.board, &board, &drawn));
        self.stage.from.clear();
        self.stage.eased = None;
        self.stage.looks.carry(&self.stage.board, &board);
        self.stage.board = board;
        if let Some(find) = &mut self.stage.find {
            find.look(&self.stage.board);
        }
        self.stage.hovered = None;
        self.stage.color();
        self.pick();
        self.lay_out(was, cx);
    }

    pub fn set_group(&mut self, group: Group, cx: &mut Context<Self>) {
        if self.stage.group != group {
            self.stage.group = group;
            self.stage.only = None;
            self.stage.bars = None;
            self.fitted = true;
            self.lay_out(Before::default(), cx);
        }
    }

    pub fn set_days(&mut self, days: i64, cx: &mut Context<Self>) {
        let days = days.clamp(1, 90);
        if self.stage.days != days {
            self.stage.days = days;
            self.stage.at = None;
            self.stop(cx);
            self.fitted = true;
            self.stage.bars = None;
            self.lay_out(self.stage.layout.before(&self.stage.board), cx);
        }
    }

    /// Shows one group's sessions as they are, and the others faint.
    pub fn set_only(&mut self, only: Option<String>, cx: &mut Context<Self>) {
        if self.stage.only != only {
            self.stage.only = only;
            self.stage.bars = None;
            self.tell(cx);
        }
    }

    /// Shows what `find` finds as bright as can be, and the rest faint.
    pub fn set_find(&mut self, mut find: Option<Find>, cx: &mut Context<Self>) {
        if find.is_none() && self.stage.find.is_none() {
            return;
        }
        if let Some(find) = &mut find {
            find.look(&self.stage.board);
        }
        self.stage.find = find;
        self.stage.bars = None;
        self.tell(cx);
    }

    pub fn set_selected(&mut self, selected: Option<String>, cx: &mut Context<Self>) {
        if self.stage.selected != selected {
            self.stage.selected = selected;
            self.pick();
            self.tell(cx);
        }
    }

    pub fn play(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.stage.playing == on {
            return;
        }
        if !on {
            return self.stop(cx);
        }
        let end = self.stage.now();
        if self.stage.at.is_none_or(|at| at >= end - NEAR * 1000) {
            self.stage.at = Some(self.stage.start());
        }
        self.stage.playing = true;
        self.ticked = Instant::now();
        self.tell(cx);
    }

    /// How many times faster than usual it plays, from the playhead on.
    pub fn set_speed(&mut self, speed: f64) {
        self.stage.speed = if speed.is_finite() {
            speed.clamp(*SPEEDS.start(), *SPEEDS.end())
        } else {
            1.0
        };
    }

    /// Goes back to now.
    pub fn live(&mut self, cx: &mut Context<Self>) {
        self.stage.at = None;
        self.stop(cx);
        self.tell(cx);
    }

    /// Puts the playhead `part` of the way through the days shown, 0 to 1, as a
    /// drag on the timeline does.
    pub fn seek_to(&mut self, part: f32, cx: &mut Context<Self>) {
        self.stop(cx);
        let (start, end) = (self.stage.start(), self.stage.now());
        input::go(
            self,
            start + ((end - start) as f64 * f64::from(part)) as i64,
            cx,
        );
    }

    pub fn fit(&mut self, cx: &mut Context<Self>) {
        self.fitted = true;
        cx.notify();
    }

    /// Zooms around the middle.
    pub fn zoom_by(&mut self, by: f32, cx: &mut Context<Self>) {
        let size = self.map.get().size;
        let middle = (f32::from(size.width) / 2.0, f32::from(size.height) / 2.0);
        self.zoom_at(by, middle, cx);
    }

    fn zoom_at(&mut self, by: f32, (x, y): (f32, f32), cx: &mut Context<Self>) {
        let camera = &mut self.stage.camera;
        let zoom = (camera.zoom * by).clamp(0.08, 6.0);
        let (wx, wy) = (camera.x + x / camera.zoom, camera.y + y / camera.zoom);
        *camera = Camera {
            x: wx - x / zoom,
            y: wy - y / zoom,
            zoom,
        };
        self.fitted = false;
        cx.notify();
    }

    /// Moves the camera to show all there is, unless the user moved it.
    fn refit(&mut self) {
        let size = self.map.get().size;
        let size = (f32::from(size.width), f32::from(size.height));
        if self.fitted
            && let Some(camera) = self.stage.fitting(size)
        {
            self.stage.camera = camera;
        }
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.stage.playing) {
            cx.emit(MapEvent::Playing(false));
        }
        if let Some(board) = self.waiting.take() {
            self.set_board(board, cx);
        }
        cx.notify();
    }

    fn pick(&mut self) {
        self.stage.family = self.stage.picked().map(|at| self.stage.board.family(at));
    }

    /// Lays the board out off the UI thread; what shows stays meanwhile.
    fn lay_out(&mut self, before: Before, cx: &mut Context<Self>) {
        self.asked += 1;
        let asked = self.asked;
        let (board, group, since) = (
            Arc::clone(&self.stage.board),
            self.stage.group,
            self.stage.since(),
        );
        let size = self.map.get().size;
        let aspect = f32::from(size.width) / f32::from(size.height).max(1.0);
        let aspect = if aspect > 0.0 {
            aspect
        } else {
            1.5
        };
        let drawn: HashMap<String, (f32, f32)> = self.stage.drawn();
        let laid = cx.background_spawn({
            let board = Arc::clone(&board);
            async move { layout::lay_out(&board, group, since, aspect, &before) }
        });
        self.laying_out = Some(cx.spawn(async move |view, cx| {
            let layout = laid.await;
            let _ = view.update(cx, |view, cx| {
                if view.asked != asked {
                    return;
                }
                view.stage.from = view
                    .stage
                    .board
                    .agents
                    .iter()
                    .map(|agent| drawn.get(&agent.id).copied())
                    .collect();
                view.stage.eased = (!drawn.is_empty() && !cx.reduce_motion()).then(Instant::now);
                view.stage.layout = Arc::new(layout);
                view.laying_out = None;
                view.tell(cx);
            });
        }));
        cx.notify();
    }

    /// Tells the owner what to show beside the map, and draws again.
    fn tell(&mut self, cx: &mut Context<Self>) {
        self.told = Instant::now();
        let (since, at) = (self.stage.since(), self.stage.moment());
        let summary = summary::summary(
            &self.stage.board,
            self.stage.group,
            since,
            at,
            self.stage.only.as_deref(),
        );
        let detail = self
            .stage
            .picked()
            .map(|one| summary::detail(&self.stage.board, one, since, at));
        let found = self.stage.find.as_ref().map(|find| {
            let (group, only) = (self.stage.group, self.stage.only.as_deref());
            find.found(&self.stage.board, since, at, |agent| {
                only.is_none_or(|only| agent.key(group) == only)
            })
        });
        let hues = Ink::of(cx).palette();
        let colors = self
            .stage
            .colors
            .iter()
            .map(|(project, color)| {
                let color = hues.get(*color).map_or(0x80_80_88, |color| *color);
                (project.clone(), format!("#{color:06x}"))
            })
            .collect();
        cx.emit(MapEvent::Now(Box::new(Now {
            board: Arc::clone(&self.stage.board),
            at: self.stage.at.unwrap_or_else(|| self.stage.now()),
            live: self.stage.at.is_none(),
            summary,
            detail,
            found,
            colors,
        })));
        cx.notify();
    }

    /// Moves the playhead by the time since the last frame.
    fn advance(&mut self, cx: &mut Context<Self>) {
        let past = self.ticked.elapsed().as_secs_f64().min(0.1);
        self.ticked = Instant::now();
        let end = self.stage.now();
        let step = time::played(end - self.stage.start(), past, self.stage.speed);
        let at = self.stage.at.unwrap_or(end) + step;
        if at >= end {
            return self.live(cx);
        }
        self.stage.at = Some(at);
        if self.told.elapsed() >= TELL {
            self.tell(cx);
        }
    }
}

/// How wide and high `bounds` are.
fn wide(bounds: Bounds<Pixels>) -> (f32, f32) {
    (bounds.size.width.into(), bounds.size.height.into())
}

impl Render for AgentMapView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.stage.playing {
            self.advance(cx);
        }
        if self
            .stage
            .eased
            .is_some_and(|since| since.elapsed() >= EASE)
        {
            self.stage.eased = None;
        }
        let at = self.stage.moment();
        let seconds = self.framed.elapsed().as_secs_f32();
        self.framed = Instant::now();
        self.stage.looks.follow(
            &self.stage.board,
            at,
            self.stage.playing,
            seconds,
            cx.reduce_motion(),
        );
        if self.stage.playing || self.stage.eased.is_some() {
            window.request_animation_frame();
        }
        let (map, over) = (cx.entity(), cx.entity());
        let track = cx.entity();
        let drawn = canvas(
            {
                let (kept, view) = (self.map.clone(), cx.entity().downgrade());
                move |bounds, _, cx| {
                    // The size is known only now: what was fitted to another
                    // is fitted again, in this frame.
                    if kept.replace(bounds).size != bounds.size {
                        let _ = view.update(cx, |view, _| view.refit());
                    }
                }
            },
            move |bounds, (), window, cx| {
                let scene = map.update(cx, |view, cx| {
                    view.refit();
                    let mut scene = scene::map(&view.stage, wide(bounds), Ink::of(cx));
                    view.stage.looks.name(std::mem::take(&mut scene.named));
                    scene.moving = view.stage.looks.moving();
                    scene
                });
                paint::map(&scene, bounds, window, cx);
                if scene.moving {
                    window.request_animation_frame();
                }
                input::listen_while_dragging(&over, window);
            },
        )
        .size_full();
        let bars = canvas(
            {
                let kept = self.track.clone();
                move |bounds, _, _| kept.set(bounds)
            },
            move |bounds, (), window, cx| {
                let scene = track.update(cx, |view, cx| {
                    scene::track(&mut view.stage, wide(bounds), Ink::of(cx))
                });
                paint::track(&scene, bounds, window, cx);
            },
        )
        .size_full();
        let theme = cx.theme();
        div()
            .id("agent-map")
            .debug_selector(|| "agent-map".into())
            .key_context("AgentMap")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(input::key))
            .child(
                div()
                    .id("agent-map-bubbles")
                    .debug_selector(|| "agent-map-bubbles".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .cursor(input::cursor(self))
                    .on_mouse_down(MouseButton::Left, cx.listener(input::down))
                    .on_mouse_move(cx.listener(input::hover))
                    .on_hover(cx.listener(|view, over: &bool, _, cx| {
                        if !over && view.stage.hovered.take().is_some() {
                            cx.notify();
                        }
                    }))
                    .on_scroll(cx.listener(input::scroll))
                    .on_pinch(cx.listener(input::pinch))
                    .child(drawn),
            )
            .child(
                div()
                    .id("agent-map-track")
                    .debug_selector(|| "agent-map-track".into())
                    .h(px(TRACK))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(theme.border)
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_down(MouseButton::Left, cx.listener(input::scrub))
                    .child(bars),
            )
    }
}
