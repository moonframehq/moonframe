//! A frame as plain shapes in the view's own pixels, worked out from the
//! board, the playhead and the camera. [`super::paint`] puts it on screen.

use {
    super::{AgentMapView, BARS, COLORS, Camera, palette},
    crate::{
        layout::Spot,
        summary,
        time::{self, Stand},
    },
    chrono::{Local, TimeZone as _, Timelike as _},
    gpui_kit::{component::ActiveTheme as _, *},
    std::{collections::HashMap, rc::Rc},
};

/// Messages this many seconds back still draw their curve.
const LATELY: i64 = 2 * 3600;
/// Names of what works are drawn up to this many.
const NAMED: usize = 14;
/// How bright what is not of the group or family asked for stays.
const FAINT: f32 = 0.18;

#[derive(Clone, Copy)]
pub(super) struct Disc {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) r: f32,
    pub(super) fill: Hsla,
    pub(super) edge: Option<(f32, Hsla)>,
}

/// Lines of one color and width, straight or bent through a third point.
pub(super) struct Lines {
    pub(super) color: Hsla,
    pub(super) width: f32,
    pub(super) lines: Vec<Curve>,
}

#[derive(Clone, Copy)]
pub(super) struct Curve {
    pub(super) from: [f32; 2],
    pub(super) to: [f32; 2],
    pub(super) bend: Option<[f32; 2]>,
}

pub(super) struct Label {
    pub(super) text: SharedString,
    pub(super) x: f32,
    /// Its middle.
    pub(super) y: f32,
    pub(super) size: f32,
    pub(super) color: Hsla,
    pub(super) bold: bool,
    /// Around `x`, or from it on.
    pub(super) centered: bool,
    pub(super) under: Option<Hsla>,
}

#[derive(Default)]
pub(super) struct Scene {
    /// Drawn in this order: each layer over the one before.
    pub(super) circles: Vec<Disc>,
    pub(super) lines: Vec<Lines>,
    pub(super) glows: Vec<Disc>,
    pub(super) bubbles: Vec<Disc>,
    pub(super) labels: Vec<Label>,
}

/// The color each project has, the last for all without one.
fn hues(cx: &App) -> [Hsla; COLORS + 1] {
    let palette = palette(cx);
    let quiet = cx.theme().muted_foreground;
    std::array::from_fn(|at| palette.get(at).map_or(quiet, |color| rgb(*color).into()))
}

pub(super) fn map(view: &AgentMapView, bounds: Bounds<Pixels>, cx: &App) -> Scene {
    let mut scene = Scene::default();
    let theme = cx.theme();
    let hues = hues(cx);
    let Camera { x, y, zoom } = view.camera;
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let screen = |spot: Spot| Spot {
        x: (spot.x - x) * zoom,
        y: (spot.y - y) * zoom,
        r: spot.r * zoom,
    };
    let shown = |spot: &Spot, more: f32| {
        let r = spot.r + more;
        spot.x + r >= 0.0 && spot.y + r >= 0.0 && spot.x - r <= width && spot.y - r <= height
    };
    let part = view.eased_by();
    let at = view.moment();
    let board = &view.board;
    let stands: Vec<Stand> = board
        .agents
        .iter()
        .map(|agent| time::stand(agent, at))
        .collect();
    let spots: Vec<Option<Spot>> = (0..board.agents.len())
        .map(|agent| view.spot(agent, part).map(screen))
        .collect();
    let picked = view.picked();
    let lit = |agent: usize| match (&view.family, &view.only) {
        (Some(family), _) => family[agent],
        (None, Some(only)) => board.agents[agent].key(view.group) == only,
        (None, None) => true,
    };

    let mut names = Vec::new();
    for circle in &view.layout.circles {
        let spot = screen(circle.spot);
        if !shown(&spot, 30.0) {
            continue;
        }
        scene.circles.push(Disc {
            x: spot.x,
            y: spot.y,
            r: spot.r,
            fill: theme.foreground.opacity(0.025 * part),
            edge: Some((1.0, theme.foreground.opacity(0.09 * part))),
        });
        let working = circle
            .members
            .iter()
            .filter(|member| stands[**member].working)
            .count();
        let text = if working > 0 {
            format!("{}  {working}", circle.key)
        } else {
            circle.key.clone()
        };
        names.push((spot, text, working > 0));
    }

    // A line to each session from the one that started it: the quiet ones in
    // one color, in one path; those at work or picked in their project's.
    let mut quiet = [Vec::new(), Vec::new()];
    let mut bright: [Vec<Curve>; COLORS + 1] = Default::default();
    for (child, parent) in board.parents.iter().enumerate() {
        let Some((child_spot, parent_spot)) = parent
            .and_then(|parent| Some((spots[child]?, spots[parent]?)))
            .filter(|_| stands[child].seen)
        else {
            continue;
        };
        let apart = |a: f32, b: f32, most: f32| (a < 0.0 && b < 0.0) || (a > most && b > most);
        if apart(child_spot.x, parent_spot.x, width) || apart(child_spot.y, parent_spot.y, height) {
            continue;
        }
        let line = Curve {
            from: [parent_spot.x, parent_spot.y],
            to: [child_spot.x, child_spot.y],
            bend: None,
        };
        let lit = lit(child);
        if lit && (stands[child].working || view.family.is_some()) {
            bright[view.color_of(child)].push(line);
        } else {
            quiet[usize::from(!lit)].push(line);
        }
    }
    let [near, faint] = quiet;
    let mut add = |color: Hsla, width: f32, lines: Vec<Curve>| {
        if !lines.is_empty() {
            scene.lines.push(Lines {
                color,
                width,
                lines,
            });
        }
    };
    add(theme.foreground.opacity(0.13), 0.9, near);
    add(theme.foreground.opacity(0.04), 0.9, faint);
    for (color, lines) in bright.into_iter().enumerate() {
        add(hues[color].opacity(0.75), 1.4, lines);
    }

    // A curve between those that wrote to each other lately.
    let mut pairs: HashMap<(usize, usize), usize> = HashMap::new();
    let first = board.links.partition_point(|link| link.at < at - LATELY);
    let last = board.links.partition_point(|link| link.at <= at);
    for link in board.links.get(first..last).unwrap_or_default() {
        let (a, b) = (link.from.min(link.to), link.from.max(link.to));
        if board.parents[a] != Some(b) && board.parents[b] != Some(a) {
            *pairs.entry((a, b)).or_default() += 1;
        }
    }
    let (mut some, mut often) = (Vec::new(), Vec::new());
    for ((a, b), count) in pairs {
        if let (Some(from), Some(to)) = (spots[a], spots[b])
            && picked.is_none_or(|picked| picked == a || picked == b)
            && (lit(a) || lit(b))
        {
            let bend = [
                (from.x + to.x) / 2.0 - (to.y - from.y) * 0.14,
                (from.y + to.y) / 2.0 + (to.x - from.x) * 0.14,
            ];
            let line = Curve {
                from: [from.x, from.y],
                to: [to.x, to.y],
                bend: Some(bend),
            };
            if count > 4 {
                often.push(line)
            } else {
                some.push(line)
            }
        }
    }
    add(theme.foreground.opacity(0.32), 1.1, some);
    add(theme.foreground.opacity(0.5), 2.2, often);

    let mut working = Vec::new();
    for (agent, spot) in spots.iter().enumerate() {
        let (Some(spot), stand) = (*spot, stands[agent]) else {
            continue;
        };
        if !stand.seen || !shown(&spot, 12.0) {
            continue;
        }
        let r = spot.r.max(1.6);
        let hue = hues[view.color_of(agent)];
        let light = if lit(agent) {
            1.0
        } else {
            FAINT
        };
        let strength = if stand.working {
            working.push((agent, spot));
            scene.glows.push(Disc {
                r: r + (r * 0.45).clamp(2.5, 7.0),
                fill: hue.opacity(0.24 * light),
                edge: None,
                ..disc(spot)
            });
            1.0
        } else {
            match stand.since {
                ..3600 => 0.62,
                3600..21_600 => 0.42,
                _ => 0.26,
            }
        };
        let marked = picked == Some(agent) || view.hovered == Some(agent);
        scene.bubbles.push(Disc {
            r,
            fill: hue.opacity(strength * light),
            edge: marked.then_some((2.0, theme.foreground)),
            ..disc(spot)
        });
    }

    let mut taken: Vec<[f32; 4]> = Vec::new();
    for (spot, text, live) in names {
        let y = spot.y - spot.r - 11.0;
        let half = text.chars().count() as f32 * 3.6;
        taken.push([spot.x - half, y - 9.0, spot.x + half, y + 9.0]);
        scene.labels.push(Label {
            text: text.into(),
            x: spot.x,
            y,
            size: 13.0,
            color: if live {
                theme.foreground
            } else {
                theme.muted_foreground
            },
            bold: true,
            centered: true,
            under: None,
        });
    }
    let mut named: Vec<(usize, Spot, bool)> = Vec::new();
    if working.len() <= NAMED {
        named.extend(
            working
                .into_iter()
                .map(|(agent, spot)| (agent, spot, false)),
        );
    }
    for agent in [picked, view.hovered].into_iter().flatten() {
        if let Some(spot) = spots[agent] {
            named.retain(|(other, ..)| *other != agent);
            named.insert(0, (agent, spot, true));
        }
    }
    for (agent, spot, always) in named {
        if !always && !lit(agent) {
            continue;
        }
        let title = cut(&board.agents[agent].title, 40);
        let wide = title.chars().count() as f32 * 6.6;
        let mut x = spot.x + spot.r + 9.0;
        if x + wide > width {
            x = (spot.x - spot.r - 9.0 - wide).max(4.0);
        }
        let place = [x - 5.0, spot.y - 10.0, x + wide + 5.0, spot.y + 10.0];
        let over = |other: &[f32; 4]| {
            place[0] < other[2] && place[2] > other[0] && place[1] < other[3] && place[3] > other[1]
        };
        if !always && taken.iter().any(over) {
            continue;
        }
        taken.push(place);
        scene.labels.push(Label {
            text: title.into(),
            x,
            y: spot.y,
            size: 12.0,
            color: theme.foreground,
            bold: false,
            centered: false,
            under: Some(theme.background.opacity(0.88)),
        });
    }
    scene
}

fn disc(spot: Spot) -> Disc {
    Disc {
        x: spot.x,
        y: spot.y,
        r: spot.r,
        fill: transparent_black(),
        edge: None,
    }
}

/// `text` in `most` characters, with an ellipsis where it was cut.
fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let kept: String = text.chars().take(most - 1).collect();
    format!("{}…", kept.trim_end())
}

pub(super) struct Track {
    /// Left, top, width, height.
    pub(super) bars: Vec<([f32; 4], Hsla)>,
    pub(super) labels: Vec<Label>,
    pub(super) head: f32,
    pub(super) head_color: Hsla,
}

/// Where the bars start in the window, and how wide they all are.
pub(super) fn rail(bounds: Bounds<Pixels>) -> (f32, f32) {
    const SIDE: f32 = 16.0;
    (
        f32::from(bounds.origin.x) + SIDE,
        f32::from(bounds.size.width) - 2.0 * SIDE,
    )
}

pub(super) fn track(view: &mut AgentMapView, bounds: Bounds<Pixels>, cx: &App) -> Track {
    let bars = match &view.bars {
        Some(bars) => Rc::clone(bars),
        None => {
            let color = |agent: usize| {
                let only = view.only.as_deref();
                only.is_none_or(|only| view.board.agents[agent].key(view.group) == only)
                    .then(|| view.color_of(agent))
            };
            let bars = Rc::new(time::bars(
                &view.board,
                view.since(),
                BARS,
                COLORS + 1,
                color,
            ));
            view.bars = Some(Rc::clone(&bars));
            bars
        },
    };
    let theme = cx.theme();
    let hues = hues(cx);
    let (left, width) = rail(bounds);
    let left = left - f32::from(bounds.origin.x);
    let foot = f32::from(bounds.size.height) - 24.0;
    let room = foot - 14.0;
    let most = bars
        .iter()
        .map(|bar| bar.iter().sum::<f32>())
        .fold(4.0_f32, f32::max);
    let step = width / BARS as f32;
    let (start, end) = (view.start(), view.now());
    let at = view.at.unwrap_or(end);
    let part = |time: i64| ((time - start) as f64 / (end - start).max(1) as f64) as f32;
    let head = left + part(at).clamp(0.0, 1.0) * width;
    let mut out = Track {
        bars: Vec::new(),
        labels: Vec::new(),
        head,
        head_color: theme.foreground,
    };
    for (index, bar) in bars.iter().enumerate() {
        let x = left + index as f32 * step;
        let light = if x <= head {
            0.9
        } else {
            0.25
        };
        let mut y = foot;
        for (color, count) in bar.iter().enumerate().filter(|(_, count)| **count > 0.0) {
            let tall = count / most * room;
            y -= tall;
            out.bars.push((
                [x, y, (step - 1.0).max(1.0), tall],
                hues[color].opacity(light),
            ));
        }
    }
    let hours: u32 = match (view.days, width > 620.0) {
        (3.., _) => 24,
        (_, true) => 6,
        (_, false) => 12,
    };
    // Every other day, or fewer, when many do not fit.
    let every = ((view.days as f32 * 44.0 / width.max(1.0)).ceil() as usize).max(1);
    let mut day = 0;
    let mut hour = start - start.rem_euclid(3_600_000) + 3_600_000;
    while hour < end {
        if let Some(when) = Local.timestamp_millis_opt(hour).single()
            && when.minute() == 0
            && when.hour().is_multiple_of(hours)
        {
            let midnight = when.hour() == 0;
            day += usize::from(midnight);
            let x = left + part(hour) * width;
            let fits = x > left + 14.0 && x < left + width - 14.0;
            if fits && (hours < 24 || day % every == 0) {
                let text = if midnight {
                    when.format(if view.days > 7 {
                        "%b %-d"
                    } else {
                        "%a"
                    })
                } else {
                    when.format("%-I %p")
                };
                out.labels.push(Label {
                    text: text.to_string().into(),
                    x,
                    y: foot + 12.0,
                    size: 11.0,
                    color: if midnight {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    },
                    bold: false,
                    centered: true,
                    under: None,
                });
            }
        }
        hour += 3_600_000;
    }
    out
}

// The lists have rows for what the map names.
const _: () = assert!(NAMED <= summary::MOST_WORKING);
