//! The GPUI view: the map over its timeline. It owns what moves by the frame
//! (the camera, the playhead, what the pointer is over), and tells its owner
//! what to show beside it as a [`MapEvent`], a few times a second at most
//! while it plays. It draws only when something in it changed.

// keep-sorted start
mod input;
mod paint;
mod scene;
// keep-sorted end

use {
    crate::{
        board::{Board, Group},
        layout::{self, Before, Layout, Spot},
        summary::{self, Detail, Summary},
        time,
    },
    gpui_kit::{component::ActiveTheme as _, *},
    input::Gesture,
    std::{
        cell::Cell,
        collections::HashMap,
        rc::Rc,
        sync::Arc,
        time::{Duration, Instant},
    },
};

const DAY: i64 = 86_400;
/// How long playing takes, however many days it shows.
const PLAY: f64 = 60.0;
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
    board: Arc<Board>,
    layout: Arc<Layout>,
    /// Where bubbles were as they began to move, and since when.
    from: Vec<Option<(f32, f32)>>,
    eased: Option<Instant>,
    /// Counts layouts asked for: only the last one is taken.
    asked: usize,
    laying_out: Option<Task<()>>,
    group: Group,
    days: i64,
    only: Option<String>,
    selected: Option<String>,
    /// Who the selected one comes from, and all that came of it.
    family: Option<Vec<bool>>,
    /// Milliseconds since 1970; none for now.
    at: Option<i64>,
    playing: bool,
    ticked: Instant,
    told: Instant,
    camera: Camera,
    /// It shows all there is, until the user moves it.
    fitted: bool,
    /// Each project's color: kept, so none changes as others come.
    colors: HashMap<String, usize>,
    bars: Option<Rc<Vec<Vec<f32>>>>,
    gesture: Option<Gesture>,
    hovered: Option<usize>,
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
            board: Arc::default(),
            layout: Arc::default(),
            from: Vec::new(),
            eased: None,
            asked: 0,
            laying_out: None,
            group: Group::default(),
            days: 2,
            only: None,
            selected: None,
            family: None,
            at: None,
            playing: false,
            ticked: now,
            told: now,
            camera: Camera {
                x: 0.0,
                y: 0.0,
                zoom: 1.0,
            },
            fitted: true,
            colors: HashMap::new(),
            bars: None,
            gesture: None,
            hovered: None,
            pointer: Point::default(),
            map: Rc::default(),
            track: Rc::default(),
            focus: cx.focus_handle(),
        }
    }

    pub fn set_board(&mut self, board: Arc<Board>, cx: &mut Context<Self>) {
        // What each was drawn at, by id, as indexes are another board's.
        let was = self.layout.before(&self.board);
        // The playhead stays at its moment, unless that fell off the start.
        self.at = self.at.map(|at| at.max(board.from));
        self.board = board;
        self.hovered = None;
        self.color(cx);
        self.pick();
        self.lay_out(was, cx);
    }

    pub fn set_group(&mut self, group: Group, cx: &mut Context<Self>) {
        if self.group != group {
            self.group = group;
            self.only = None;
            self.bars = None;
            self.fitted = true;
            self.lay_out(Before::default(), cx);
        }
    }

    pub fn set_days(&mut self, days: i64, cx: &mut Context<Self>) {
        let days = days.clamp(1, 90);
        if self.days != days {
            self.days = days;
            self.at = None;
            self.stop(cx);
            self.fitted = true;
            self.bars = None;
            self.lay_out(self.layout.before(&self.board), cx);
        }
    }

    /// Shows one group's sessions as they are, and the others faint.
    pub fn set_only(&mut self, only: Option<String>, cx: &mut Context<Self>) {
        if self.only != only {
            self.only = only;
            self.bars = None;
            self.tell(cx);
        }
    }

    pub fn set_selected(&mut self, selected: Option<String>, cx: &mut Context<Self>) {
        if self.selected != selected {
            self.selected = selected;
            self.pick();
            self.tell(cx);
        }
    }

    pub fn play(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.playing == on {
            return;
        }
        if !on {
            return self.stop(cx);
        }
        let end = self.now();
        if self.at.is_none_or(|at| at >= end - NEAR * 1000) {
            self.at = Some(self.start());
        }
        self.playing = true;
        self.ticked = Instant::now();
        self.tell(cx);
    }

    /// Goes back to now.
    pub fn live(&mut self, cx: &mut Context<Self>) {
        self.at = None;
        self.stop(cx);
        self.tell(cx);
    }

    /// Puts the playhead `part` of the way through the days shown, 0 to 1, as a
    /// drag on the timeline does.
    pub fn seek_to(&mut self, part: f32, cx: &mut Context<Self>) {
        self.stop(cx);
        let (start, end) = (self.start(), self.now());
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
        let camera = &mut self.camera;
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

    fn stop(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.playing) {
            cx.emit(MapEvent::Playing(false));
        }
        cx.notify();
    }

    /// The board's end, and where the days shown start, since 1970.
    fn now(&self) -> i64 {
        self.board.from + self.board.end * 1000
    }

    fn start(&self) -> i64 {
        self.now() - (self.days * DAY).min(self.board.end) * 1000
    }

    /// The days shown start, and the playhead, in the board's seconds.
    fn since(&self) -> i64 {
        (self.board.end - self.days * DAY).max(0)
    }

    fn moment(&self) -> i64 {
        self.at.map_or(self.board.end, |at| {
            ((at - self.board.from) / 1000).clamp(0, self.board.end)
        })
    }

    fn picked(&self) -> Option<usize> {
        let id = self.selected.as_ref()?;
        self.board.agents.iter().position(|agent| agent.id == *id)
    }

    fn pick(&mut self) {
        self.family = self.picked().map(|at| self.board.family(at));
    }

    /// Gives each project new here a color, those that worked most first.
    fn color(&mut self, _: &mut Context<Self>) {
        self.bars = None;
        let mut new: HashMap<&str, i64> = HashMap::new();
        for agent in &self.board.agents {
            if !self.colors.contains_key(&agent.project) {
                *new.entry(&agent.project).or_default() += time::worked(agent, 0, self.board.end);
            }
        }
        let mut new: Vec<(&str, i64)> = new.into_iter().collect();
        new.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        for (project, _) in new {
            let next = self.colors.len().min(COLORS);
            self.colors.insert(project.to_owned(), next);
        }
    }

    /// The color a project has, [`COLORS`] for those past the last.
    fn color_of(&self, agent: usize) -> usize {
        let project = &self.board.agents[agent].project;
        self.colors.get(project).copied().unwrap_or(COLORS)
    }

    /// Lays the board out off the UI thread; what shows stays meanwhile.
    fn lay_out(&mut self, before: Before, cx: &mut Context<Self>) {
        self.asked += 1;
        let asked = self.asked;
        let (board, group, since) = (Arc::clone(&self.board), self.group, self.since());
        let size = self.map.get().size;
        let aspect = f32::from(size.width) / f32::from(size.height).max(1.0);
        let aspect = if aspect > 0.0 {
            aspect
        } else {
            1.5
        };
        // Indexes into the old layout mean nothing on a new board.
        let drawn: HashMap<String, (f32, f32)> = self.drawn();
        let laid = cx.background_spawn({
            let board = Arc::clone(&board);
            async move { layout::lay_out(&board, group, since, aspect, &before) }
        });
        if self.layout.spots.len() != self.board.agents.len() {
            // Until the layout comes, the old places under the new indexes.
            let spots = self.board.agents.iter().map(|_| None).collect();
            self.layout = Arc::new(Layout {
                circles: Vec::new(),
                spots,
            });
        }
        self.laying_out = Some(cx.spawn(async move |view, cx| {
            let layout = laid.await;
            let _ = view.update(cx, |view, cx| {
                if view.asked != asked {
                    return;
                }
                view.from = view
                    .board
                    .agents
                    .iter()
                    .map(|agent| drawn.get(&agent.id).copied())
                    .collect();
                view.eased = (!drawn.is_empty() && !cx.reduce_motion()).then(Instant::now);
                view.layout = Arc::new(layout);
                view.laying_out = None;
                view.tell(cx);
            });
        }));
        cx.notify();
    }

    /// Where each bubble is drawn now, by id.
    fn drawn(&self) -> HashMap<String, (f32, f32)> {
        let part = self.eased_by();
        self.board
            .agents
            .iter()
            .enumerate()
            .filter_map(|(at, agent)| {
                let spot = self.spot(at, part)?;
                Some((agent.id.clone(), (spot.x, spot.y)))
            })
            .collect()
    }

    /// How far bubbles are on the way to their places, 0 to 1.
    fn eased_by(&self) -> f32 {
        self.eased.map_or(1.0, |since| {
            let part = since.elapsed().as_secs_f32() / EASE.as_secs_f32();
            1.0 - (1.0 - part.min(1.0)).powi(3)
        })
    }

    fn spot(&self, agent: usize, part: f32) -> Option<Spot> {
        let spot = (*self.layout.spots.get(agent)?)?;
        let from = self.from.get(agent).copied().flatten();
        Some(match from.filter(|_| part < 1.0) {
            Some((x, y)) => Spot {
                x: x + (spot.x - x) * part,
                y: y + (spot.y - y) * part,
                r: spot.r,
            },
            None => spot,
        })
    }

    /// Tells the owner what to show beside the map, and draws again.
    fn tell(&mut self, cx: &mut Context<Self>) {
        self.told = Instant::now();
        let (since, at) = (self.since(), self.moment());
        let summary = summary::summary(&self.board, self.group, since, at, self.only.as_deref());
        let detail = self
            .picked()
            .map(|one| summary::detail(&self.board, one, since, at));
        let hues = palette(cx);
        let colors = self
            .colors
            .iter()
            .map(|(project, color)| {
                let color = hues.get(*color).map_or(0x80_80_88, |color| *color);
                (project.clone(), format!("#{color:06x}"))
            })
            .collect();
        cx.emit(MapEvent::Now(Box::new(Now {
            board: Arc::clone(&self.board),
            at: self.at.unwrap_or_else(|| self.now()),
            live: self.at.is_none(),
            summary,
            detail,
            colors,
        })));
        cx.notify();
    }

    /// Moves the playhead by the time since the last frame.
    fn advance(&mut self, cx: &mut Context<Self>) {
        let past = self.ticked.elapsed().as_secs_f64().min(0.1);
        self.ticked = Instant::now();
        let end = self.now();
        let step = (end - self.start()) as f64 * past / PLAY;
        let at = self.at.unwrap_or(end) + step as i64;
        if at >= end {
            return self.live(cx);
        }
        self.at = Some(at);
        if self.told.elapsed() >= TELL {
            self.tell(cx);
        }
    }

    /// The camera that shows all there is, in the map's box.
    fn fitting(&self) -> Option<Camera> {
        let [x0, y0, x1, y1] = self.layout.bounds()?;
        let size = self.map.get().size;
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        // Each circle's name is over it.
        let y0 = y0 - 26.0;
        let zoom = ((width - 32.0) / (x1 - x0))
            .min((height - 28.0) / (y1 - y0))
            .clamp(0.08, 2.0);
        Some(Camera {
            x: (x0 + x1) / 2.0 - width / 2.0 / zoom,
            y: (y0 + y1) / 2.0 - height / 2.0 / zoom,
            zoom,
        })
    }
}

/// The projects' colors in the theme shown.
fn palette(cx: &App) -> &'static [u32; COLORS] {
    if cx.theme().is_dark() {
        &DARK
    } else {
        &LIGHT
    }
}

impl Render for AgentMapView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.playing {
            self.advance(cx);
        }
        if self.eased.is_some_and(|since| since.elapsed() >= EASE) {
            self.eased = None;
        }
        if self.playing || self.eased.is_some() {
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
                        let _ = view.update(cx, |view, _| {
                            if view.fitted
                                && let Some(camera) = view.fitting()
                            {
                                view.camera = camera;
                            }
                        });
                    }
                }
            },
            move |bounds, (), window, cx| {
                let scene = map.update(cx, |view, cx| {
                    if view.fitted
                        && let Some(camera) = view.fitting()
                    {
                        view.camera = camera;
                    }
                    scene::map(view, bounds, cx)
                });
                paint::map(&scene, bounds, window, cx);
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
                let scene = track.update(cx, |view, cx| scene::track(view, bounds, cx));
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
                        if !over && view.hovered.take().is_some() {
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
