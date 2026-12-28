//! What a frame is made of: the board, the playhead over it, the camera and
//! how each session looks. It holds nothing of the window, so a film of it
//! ([`super::film`]) is made on another thread, from a copy.

use {
    super::{COLORS, Camera, DARK, DAY, EASE, LIGHT, looks::Looks},
    crate::{
        board::{Board, Group},
        find::Find,
        layout::{Layout, Spot},
        time,
    },
    gpui_kit::{App, Hsla, component::ActiveTheme as _},
    std::{collections::HashMap, sync::Arc, time::Instant},
};

/// The theme's colors a frame is drawn in.
#[derive(Clone, Copy)]
pub(super) struct Ink {
    pub(super) background: Hsla,
    pub(super) foreground: Hsla,
    pub(super) muted: Hsla,
    pub(super) dark: bool,
}

impl Ink {
    pub(super) fn of(cx: &App) -> Self {
        let theme = cx.theme();
        Self {
            background: theme.background,
            foreground: theme.foreground,
            muted: theme.muted_foreground,
            dark: theme.is_dark(),
        }
    }

    /// The projects' colors.
    pub(super) fn palette(self) -> &'static [u32; COLORS] {
        if self.dark {
            &DARK
        } else {
            &LIGHT
        }
    }
}

#[derive(Clone)]
pub(super) struct Stage {
    pub(super) board: Arc<Board>,
    pub(super) layout: Arc<Layout>,
    /// Where bubbles were as they began to move, and since when.
    pub(super) from: Vec<Option<(f32, f32)>>,
    pub(super) eased: Option<Instant>,
    pub(super) group: Group,
    pub(super) days: i64,
    pub(super) only: Option<String>,
    /// What is searched for: the rest is faint.
    pub(super) find: Option<Find>,
    pub(super) selected: Option<String>,
    /// Who the selected one comes from, and all that came of it.
    pub(super) family: Option<Vec<bool>>,
    /// Milliseconds since 1970; none for now.
    pub(super) at: Option<i64>,
    pub(super) playing: bool,
    /// How many times faster than usual it plays.
    pub(super) speed: f64,
    pub(super) looks: Looks,
    pub(super) camera: Camera,
    /// Each project's color: kept, so none changes as others come.
    pub(super) colors: HashMap<String, usize>,
    pub(super) bars: Option<Arc<Vec<Vec<f32>>>>,
    pub(super) hovered: Option<usize>,
    /// Leaves out what sessions, projects and computers are called.
    pub(super) nameless: bool,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            board: Arc::default(),
            layout: Arc::default(),
            from: Vec::new(),
            eased: None,
            group: Group::default(),
            days: 2,
            only: None,
            find: None,
            selected: None,
            family: None,
            at: None,
            playing: false,
            speed: 1.0,
            looks: Looks::default(),
            camera: Camera {
                x: 0.0,
                y: 0.0,
                zoom: 1.0,
            },
            colors: HashMap::new(),
            bars: None,
            hovered: None,
            nameless: false,
        }
    }
}

impl Stage {
    /// The board's end, and where the days shown start, since 1970.
    pub(super) fn now(&self) -> i64 {
        self.board.from + self.board.end * 1000
    }

    pub(super) fn start(&self) -> i64 {
        self.now() - (self.days * DAY).min(self.board.end) * 1000
    }

    /// The days shown start, and the playhead, in the board's seconds.
    pub(super) fn since(&self) -> i64 {
        (self.board.end - self.days * DAY).max(0)
    }

    pub(super) fn moment(&self) -> i64 {
        self.at.map_or(self.board.end, |at| {
            ((at - self.board.from) / 1000).clamp(0, self.board.end)
        })
    }

    pub(super) fn picked(&self) -> Option<usize> {
        let id = self.selected.as_ref()?;
        self.board.agents.iter().position(|agent| agent.id == *id)
    }

    /// Whether the group kept bright, if any, and the search have it.
    pub(super) fn wanted(&self, agent: usize) -> bool {
        let of = |only: &String| self.board.agents[agent].key(self.group) == only;
        self.only.as_ref().is_none_or(of) && self.find.as_ref().is_none_or(|find| find.finds(agent))
    }

    /// The color a project has, [`COLORS`] for those past the last.
    pub(super) fn color_of(&self, agent: usize) -> usize {
        let project = &self.board.agents[agent].project;
        self.colors.get(project).copied().unwrap_or(COLORS)
    }

    /// Where each bubble is drawn now, by id.
    pub(super) fn drawn(&self) -> HashMap<String, (f32, f32)> {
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
    pub(super) fn eased_by(&self) -> f32 {
        self.eased.map_or(1.0, |since| {
            let part = since.elapsed().as_secs_f32() / EASE.as_secs_f32();
            1.0 - (1.0 - part.min(1.0)).powi(3)
        })
    }

    pub(super) fn spot(&self, agent: usize, part: f32) -> Option<Spot> {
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

    /// Gives each project new here a color, those that worked most first.
    pub(super) fn color(&mut self) {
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

    /// The camera that shows all there is, in a box this wide and high.
    pub(super) fn fitting(&self, (width, height): (f32, f32)) -> Option<Camera> {
        let [x0, y0, x1, y1] = self.layout.bounds()?;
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
