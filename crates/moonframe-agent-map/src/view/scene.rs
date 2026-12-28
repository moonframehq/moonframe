//! A frame as plain shapes in the view's own pixels, worked out from the
//! board, the playhead and the camera. [`super::paint`] puts it on screen.

use {
    super::{
        BARS, COLORS, Camera,
        curve::Curve,
        looks::Look,
        stage::{Ink, Stage},
    },
    crate::{board::Group, layout::Spot, summary, time},
    chrono::{Local, TimeZone as _, Timelike as _},
    gpui_kit::*,
    std::{collections::HashMap, sync::Arc},
};

/// Messages this many seconds back still draw their curve.
const LATELY: i64 = 2 * 3600;
/// Names of what works are drawn up to this many.
const NAMED: usize = 14;
/// How bright what is not of the group or family asked for stays.
const FAINT: f32 = 0.18;
/// Lines of one color fade in this many steps, each a path of its own.
const STEPS: usize = 4;
/// While it plays, a curve stays this many seconds for the eye.
const CURVES: f64 = 0.6;
/// The most messages looked through for that.
const MESSAGES: usize = 400;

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
    /// What follows it, which does not move it as it comes and goes.
    pub(super) after: Option<(SharedString, Hsla)>,
}

#[derive(Default)]
pub(super) struct Scene {
    /// Drawn in this order: each layer over the one before.
    pub(super) circles: Vec<Disc>,
    pub(super) lines: Vec<Lines>,
    pub(super) glows: Vec<Disc>,
    pub(super) bubbles: Vec<Disc>,
    pub(super) labels: Vec<Label>,
    /// The sessions there is room to name.
    pub(super) named: Vec<bool>,
    /// The next frame differs by itself.
    pub(super) moving: bool,
}

/// Which of [`STEPS`] a part from 0 to 1 is drawn in, if any, and how bright
/// a step is.
fn step(part: f32) -> Option<usize> {
    ((part * STEPS as f32).round() as usize).checked_sub(1)
}

fn bright(step: usize) -> f32 {
    (step + 1) as f32 / STEPS as f32
}

/// `a` turning into `b`.
fn between(a: Hsla, b: Hsla, part: f32) -> Hsla {
    let (a, b) = (Rgba::from(a), Rgba::from(b));
    let mix = |a: f32, b: f32| a + (b - a) * part;
    Rgba {
        r: mix(a.r, b.r),
        g: mix(a.g, b.g),
        b: mix(a.b, b.b),
        a: mix(a.a, b.a),
    }
    .into()
}

/// The color each project has, the last for all without one.
fn hues(ink: Ink) -> [Hsla; COLORS + 1] {
    let palette = ink.palette();
    let quiet = ink.muted;
    std::array::from_fn(|at| palette.get(at).map_or(quiet, |color| rgb(*color).into()))
}

/// The map in a box this `width` and `height`.
pub(super) fn map(view: &Stage, (width, height): (f32, f32), ink: Ink) -> Scene {
    let mut scene = Scene::default();
    let hues = hues(ink);
    let Camera { x, y, zoom } = view.camera;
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
    let looks: Vec<Look> = (0..board.agents.len())
        .map(|agent| view.looks.of(agent))
        .collect();
    let spots: Vec<Option<Spot>> = (0..board.agents.len())
        .map(|agent| view.spot(agent, part).map(screen))
        .collect();
    let picked = view.picked();
    // A search stays in sight while one it found is picked.
    let family = view.family.as_ref().filter(|_| view.find.is_none());
    let lit = |agent: usize| family.map_or_else(|| view.wanted(agent), |family| family[agent]);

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
            fill: ink.foreground.opacity(0.025 * part),
            edge: Some((1.0, ink.foreground.opacity(0.09 * part))),
        });
        let working = circle
            .members
            .iter()
            .filter(|member| looks[**member].glow >= 0.5)
            .count();
        let live = circle
            .members
            .iter()
            .map(|member| looks[*member].glow)
            .fold(0.0, f32::max);
        // While it searches, how many it found there instead.
        let (count, live) = if view.find.is_some() {
            let found = |member: &&usize| looks[**member].seen > 0.0 && lit(**member);
            let found = circle.members.iter().filter(found).count();
            (found, f32::from(u8::from(found > 0)))
        } else {
            (working.max(1), live)
        };
        names.push((spot, circle.key.clone(), count, live));
    }

    // A line to each session from the one that started it: the quiet ones in
    // one color, in one path; those at work or picked in their project's.
    let mut quiet = [Vec::new(), Vec::new()];
    let mut lively: [[Vec<Curve>; STEPS]; COLORS + 1] = Default::default();
    for (child, parent) in board.parents.iter().enumerate() {
        let Some((child_spot, parent_spot)) = parent
            .and_then(|parent| Some((spots[child]?, spots[parent]?)))
            .filter(|_| looks[child].seen > 0.0)
        else {
            continue;
        };
        let apart = |a: f32, b: f32, most: f32| (a < 0.0 && b < 0.0) || (a > most && b > most);
        if apart(child_spot.x, parent_spot.x, width) || apart(child_spot.y, parent_spot.y, height) {
            continue;
        }
        // It reaches the child as that comes up.
        let line = Curve::new([parent_spot.x, parent_spot.y], [child_spot.x, child_spot.y])
            .until(looks[child].seen);
        let lit = lit(child);
        let lively_by = match (lit, family.is_some()) {
            (false, _) => None,
            (true, true) => Some(STEPS - 1),
            (true, false) => step(looks[child].glow),
        };
        if let Some(step) = lively_by {
            lively[view.color_of(child)][step].push(line);
        }
        if lively_by != Some(STEPS - 1) {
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
    add(ink.foreground.opacity(0.13), 0.9, near);
    add(ink.foreground.opacity(0.04), 0.9, faint);
    for (color, steps) in lively.into_iter().enumerate() {
        for (step, lines) in steps.into_iter().enumerate() {
            add(hues[color].opacity(0.75 * bright(step)), 1.4, lines);
        }
    }

    // A curve between those that wrote to each other lately.
    // How often, and how near the last time was, 0 to 1.
    let mut pairs: HashMap<(usize, usize), (usize, f32)> = HashMap::new();
    let lately = if view.playing {
        let played = time::played(view.now() - view.start(), CURVES, view.speed) / 1000;
        LATELY.max(played)
    } else {
        LATELY
    };
    let last = board.links.partition_point(|link| link.at <= at);
    let usual = board.links.partition_point(|link| link.at < at - LATELY);
    let first = board.links.partition_point(|link| link.at < at - lately);
    // Those of the usual time, and with many of them no more than that.
    let first = first.max(last.saturating_sub(MESSAGES)).min(usual);
    // The oldest of them is the one about to go.
    let lately = match board.links.get(first) {
        Some(link) if first > 0 => (at - link.at).clamp(LATELY, lately),
        _ => lately,
    };
    for link in board.links.get(first..last).unwrap_or_default() {
        let (a, b) = (link.from.min(link.to), link.from.max(link.to));
        if board.parents[a] != Some(b) && board.parents[b] != Some(a) {
            let pair = pairs.entry((a, b)).or_default();
            pair.0 += 1;
            pair.1 = 1.0 - (at - link.at) as f32 / lately as f32;
        }
    }
    let (mut some, mut often): ([Vec<Curve>; STEPS], [Vec<Curve>; STEPS]) = Default::default();
    for ((a, b), (count, near)) in pairs {
        // As bright as ever at first; it goes in the last third.
        let Some(step) = step((near * 3.0).min(1.0)) else {
            continue;
        };
        if let (Some(from), Some(to)) = (spots[a], spots[b])
            && picked.is_none_or(|picked| picked == a || picked == b)
            && (lit(a) || lit(b))
        {
            let line = Curve::new([from.x, from.y], [to.x, to.y]);
            if count > 4 {
                often[step].push(line)
            } else {
                some[step].push(line)
            }
        }
    }
    for (step, lines) in some.into_iter().enumerate() {
        add(ink.foreground.opacity(0.32 * bright(step)), 1.1, lines);
    }
    for (step, lines) in often.into_iter().enumerate() {
        add(ink.foreground.opacity(0.5 * bright(step)), 2.2, lines);
    }

    let mut working = Vec::new();
    for (agent, spot) in spots.iter().enumerate() {
        let (Some(spot), look) = (*spot, looks[agent]) else {
            continue;
        };
        if look.seen <= 0.0 || !shown(&spot, 12.0) {
            continue;
        }
        // It grows from half its size, and softly at the end.
        let grown = 1.0 - (1.0 - look.seen).powi(2);
        let r = spot.r.max(1.6) * (0.5 + 0.5 * grown);
        let hue = hues[view.color_of(agent)];
        let light = if lit(agent) {
            1.0
        } else {
            FAINT
        };
        if look.glow > 0.0 {
            scene.glows.push(Disc {
                r: r + (r * 0.45).clamp(2.5, 7.0) * look.glow,
                fill: hue.opacity(0.24 * light * look.glow),
                edge: None,
                ..disc(spot)
            });
        }
        if look.glow >= 0.5 || look.name > 0.0 {
            working.push((agent, spot));
        }
        // What a search found is as bright however long ago it worked.
        let light_by = if view.find.is_some() && lit(agent) {
            1.0
        } else {
            look.light + (1.0 - look.light) * look.glow
        };
        let strength = light_by * look.seen;
        let marked = picked == Some(agent) || view.hovered == Some(agent);
        scene.bubbles.push(Disc {
            r,
            fill: hue.opacity(strength * light),
            edge: marked.then_some((2.0, ink.foreground)),
            ..disc(spot)
        });
    }

    let mut taken: Vec<[f32; 4]> = Vec::new();
    // What an agent is called tells nothing of who runs it.
    if view.nameless && view.group != Group::App {
        names.clear();
    }
    for (spot, text, count, live) in names {
        let y = spot.y - spot.r - 11.0;
        let half = text.chars().count() as f32 * 3.6;
        taken.push([spot.x - half, y - 9.0, spot.x + half, y + 9.0]);
        scene.labels.push(Label {
            text: text.into(),
            x: spot.x,
            y,
            size: 13.0,
            color: between(ink.muted, ink.foreground, live),
            bold: true,
            centered: true,
            under: None,
            after: (live > 0.0)
                .then(|| (format!("  {count}").into(), ink.foreground.opacity(live))),
        });
    }
    let mut named: Vec<(usize, Spot, bool)> = Vec::new();
    // Too many to tell apart: those there go, and none comes.
    let crowd = working
        .iter()
        .filter(|(agent, _)| looks[*agent].glow >= 0.5)
        .count()
        > NAMED;
    // A name that is there keeps its place from one that would come.
    working.sort_by(|(a, _), (b, _)| looks[*b].name.total_cmp(&looks[*a].name));
    named.extend(
        working
            .into_iter()
            .map(|(agent, spot)| (agent, spot, false)),
    );
    scene.named = vec![false; board.agents.len()];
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
        let there = readable(looks[agent].name);
        let free = !taken.iter().any(over);
        scene.named[agent] = always || (free && !crowd && looks[agent].glow >= 0.5);
        if !free && !always && there <= 0.0 {
            continue;
        }
        taken.push(place);
        let there = if always {
            1.0
        } else {
            there
        };
        if there <= 0.0 || view.nameless {
            continue;
        }
        scene.labels.push(Label {
            text: title.into(),
            x,
            y: spot.y,
            size: 12.0,
            color: ink.foreground.opacity(there),
            bold: false,
            centered: false,
            under: Some(ink.background.opacity(0.88 * there)),
            after: None,
        });
    }
    scene
}

/// How much of a name shows: one that only began to come is not there yet.
fn readable(name: f32) -> f32 {
    let part = ((name - 0.3) / 0.6).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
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

/// Where the bars start in a timeline this `width`, and how wide they all are.
pub(super) fn rail(width: f32) -> (f32, f32) {
    const SIDE: f32 = 16.0;
    (SIDE, width - 2.0 * SIDE)
}

pub(super) fn track(view: &mut Stage, (width, height): (f32, f32), ink: Ink) -> Track {
    let bars = match &view.bars {
        Some(bars) => Arc::clone(bars),
        None => {
            let color = |agent: usize| view.wanted(agent).then(|| view.color_of(agent));
            let bars = Arc::new(time::bars(
                &view.board,
                view.since(),
                BARS,
                COLORS + 1,
                color,
            ));
            view.bars = Some(Arc::clone(&bars));
            bars
        },
    };
    let hues = hues(ink);
    let (left, width) = rail(width);
    let foot = height - 24.0;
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
        head_color: ink.foreground,
    };
    for (index, bar) in bars.iter().enumerate() {
        let x = left + index as f32 * step;
        // The one under the playhead comes up as that crosses it.
        let light = 0.25 + 0.65 * ((head - x) / step.max(0.1)).clamp(0.0, 1.0);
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
                        ink.foreground
                    } else {
                        ink.muted
                    },
                    bold: false,
                    centered: true,
                    under: None,
                    after: None,
                });
            }
        }
        hour += 3_600_000;
    }
    out
}

// The lists have rows for what the map names.
const _: () = assert!(NAMED <= summary::MOST_WORKING);
