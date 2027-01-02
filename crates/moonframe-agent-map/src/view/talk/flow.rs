//! Who sends events to whom: publishers, their streams and those that follow
//! them side by side, joined by links as wide as what went along them by the
//! playhead, with a light along a link for each event that comes.

use {
    super::{Made, TalkView, look},
    crate::{
        flow::{Flow, Side},
        view::{COLORS, stage::Ink},
    },
    gpui_kit::{
        component::{ActiveTheme as _, tooltip::Tooltip},
        prelude::FluentBuilder as _,
        *,
    },
    std::{
        collections::HashMap,
        ops::Range,
        sync::Arc,
        time::{Duration, Instant},
    },
};

/// A node's height, and the least there is from one to the next.
const NODE: f32 = 52.0;
const PITCH: f32 = 62.0;
/// How wide each of the three columns is, as a part of the whole.
const WIDE: f32 = 0.24;
const MARGIN: f32 = 24.0;
/// How long a light takes along a link, and a node to go out again.
const HOP: Duration = Duration::from_millis(620);
const GLOW: Duration = Duration::from_millis(420);
/// Of events that come at once, a light for one this often on a link, and so
/// many lights at most.
const EVERY: Duration = Duration::from_millis(90);
const MOST: usize = 160;
/// The events last passed that still get a light, when many pass in a frame.
const LAST: usize = 40;
/// The widest link and the thinnest with an event.
const THICK: f32 = 13.0;
const THIN: f32 = 1.5;
/// Links that leave closer to each other than this leave the same node.
const BESIDE: f32 = 22.0;
/// With more links than this their numbers would hide them: a picked node's
/// are shown alone.
const NUMBERED: usize = 24;

/// A light on its way along the link `link` of the flow shown.
struct Light {
    link: usize,
    /// When it leaves, which may be yet to come.
    leaves: Instant,
}

/// What moves, and the node picked: its name, side and package.
#[derive(Default)]
pub(super) struct Stage {
    lights: Vec<Light>,
    picked: Option<Key>,
    scroll: ScrollHandle,
}

type Key = (Side, Arc<str>, Arc<str>);

fn key(flow: &Flow, node: usize) -> Key {
    let node = &flow.nodes[node];
    (node.side, Arc::clone(&node.name), Arc::clone(&node.package))
}

impl Stage {
    /// Another flow shows from now on: `live`, what is new in it comes in.
    pub(super) fn change(&mut self, before: &Made, now: &Made, live: bool, cx: &App) {
        let (Some(before), Some(now)) = (&before.flow, &now.flow) else {
            return self.lights.clear();
        };
        // What is on its way stays on it.
        let was = now.before(before);
        self.lights.retain_mut(|light| {
            let link = was.iter().position(|was| *was == Some(light.link));
            light.link = link.unwrap_or_default();
            link.is_some()
        });
        if !live || cx.reduce_motion() {
            return;
        }
        let news = now.news(before);
        let sent: Vec<usize> = news
            .iter()
            .map(|link| &now.links[*link])
            .filter(|link| now.nodes[link.from].side == Side::From)
            .map(|link| link.to)
            .collect();
        for link in news {
            // One told at once waits for the event to be at its stream.
            let after = sent.contains(&now.links[link].from);
            self.light(link, after);
        }
    }

    /// The events of `lines` pass as it plays.
    pub(super) fn play(&mut self, flow: &Flow, lines: Range<usize>) {
        for line in lines.start.max(lines.end.saturating_sub(LAST))..lines.end {
            for link in flow.way(line) {
                let first = flow.nodes[flow.links[link].from].side == Side::From;
                self.light(link, !first);
            }
        }
    }

    fn light(&mut self, link: usize, after: bool) {
        let now = Instant::now();
        let leaves = if after {
            now + HOP
        } else {
            now
        };
        let last = self.lights.iter().rev().find(|light| light.link == link);
        let soon = last.is_some_and(|light| leaves.saturating_duration_since(light.leaves) < EVERY);
        if !soon && self.lights.len() < MOST {
            self.lights.push(Light { link, leaves });
        }
    }

    /// Puts out what has arrived; whether anything still moves.
    pub(super) fn moves(&mut self) -> bool {
        self.lights
            .retain(|light| light.leaves.elapsed() < HOP + GLOW);
        self.lit()
    }

    pub(super) fn lit(&self) -> bool {
        !self.lights.is_empty()
    }

    /// Whether a node was picked.
    pub(super) fn unpick(&mut self) -> bool {
        self.picked.take().is_some()
    }

    /// How brightly each node shines that a light has just left or reached.
    fn glow(&self, flow: &Flow) -> HashMap<usize, f32> {
        let mut glow = HashMap::new();
        for light in &self.lights {
            let Some(gone) = Instant::now().checked_duration_since(light.leaves) else {
                continue;
            };
            let link = &flow.links[light.link];
            let mut shine = |node: usize, since: Duration| {
                let left = 1.0 - since.as_secs_f32() / GLOW.as_secs_f32();
                let shines: &mut f32 = glow.entry(node).or_default();
                *shines = shines.max(left.clamp(0.0, 1.0));
            };
            if flow.nodes[link.from].side == Side::From {
                shine(link.from, gone);
            }
            if let Some(there) = gone.checked_sub(HOP) {
                shine(link.to, there);
            }
        }
        glow
    }
}

/// Each node's color: a publisher's its own, a stream's the publisher's, and a
/// follower's its own if it publishes too.
fn colors(flow: &Flow, cx: &App) -> Vec<Hsla> {
    let quiet = cx.theme().muted_foreground;
    let palette = Ink::of(cx).palette();
    let mut colors = vec![quiet; flow.nodes.len()];
    let mut own = HashMap::new();
    for (at, node) in flow.columns[0].iter().enumerate().take(COLORS) {
        colors[*node] = rgb(palette[at]).into();
        let node = &flow.nodes[*node];
        own.insert((&node.name, &node.package), rgb(palette[at]).into());
    }
    for link in &flow.links {
        if flow.nodes[link.to].side == Side::Stream {
            colors[link.to] = colors[link.from];
        }
    }
    for node in &flow.columns[2] {
        let one = &flow.nodes[*node];
        if let Some(color) = own.get(&(&one.name, &one.package)) {
            colors[*node] = *color;
        }
    }
    colors
}

/// The nodes on the way to and from `node`, with it.
fn near(flow: &Flow, node: usize) -> Vec<bool> {
    let mut near = vec![false; flow.nodes.len()];
    near[node] = true;
    let side = flow.nodes[node].side;
    // From a publisher on to the followers, and from a follower back.
    for _ in 0..2 {
        for link in &flow.links {
            if near[link.from] && (side != Side::To) && link.to != node {
                near[link.to] |= flow.nodes[link.from].side != Side::From || side == Side::From;
            }
            if near[link.to] && (side != Side::From) && link.from != node {
                near[link.from] |= flow.nodes[link.to].side != Side::To || side == Side::To;
            }
        }
    }
    near
}

pub(super) fn body(
    view: &TalkView,
    flow: &Arc<Flow>,
    cx: &mut Context<TalkView>,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let quiet = theme.muted_foreground;
    let all = div()
        .id("agent-flow")
        .debug_selector(|| "agent-flow".into())
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col();
    if flow.talk.lines.is_empty() {
        let nothing = div().text_color(quiet).child("No events in this time");
        let nothing = nothing.when(!view.given, |nothing| nothing.invisible());
        return all.items_center().justify_center().child(nothing);
    }
    let colors = colors(flow, cx);
    let picked = view.stage.picked.as_ref();
    let picked =
        picked.and_then(|picked| (0..flow.nodes.len()).find(|node| key(flow, *node) == *picked));
    let near = picked.map(|node| near(flow, node));
    let glow = view.stage.glow(flow);
    let at = view.moment();
    let names = ["Published by", "Stream", "Followed by"].map(|name| {
        div()
            .w(relative(WIDE))
            .text_xs()
            .text_color(quiet)
            .child(name)
    });
    let head = div()
        .flex_shrink_0()
        .flex()
        .justify_between()
        .px(px(MARGIN))
        .pt(px(12.0))
        .children(names);
    let columns = flow.columns.iter().map(|column| {
        let nodes = column.iter().map(|node| {
            let faint = near.as_ref().is_some_and(|near| !near[*node]);
            let look = NodeLook {
                color: colors[*node],
                glow: glow.get(node).copied().unwrap_or_default(),
                picked: picked == Some(*node),
                faint,
            };
            card(flow, *node, at, &look, cx)
        });
        div()
            .w(relative(WIDE))
            .flex()
            .flex_col()
            .justify_around()
            .children(nodes.collect::<Vec<_>>())
    });
    let columns: Vec<_> = columns.collect();
    let most = flow.columns.iter().map(Vec::len).max().unwrap_or(0);
    let stage = div()
        .relative()
        .flex_shrink_0()
        .w_full()
        .min_h_full()
        .h(px(most as f32 * PITCH))
        .px(px(MARGIN))
        .flex()
        .items_stretch()
        .justify_between()
        .child(links(view, flow, colors, near, cx).absolute().inset_0())
        .children(columns);
    all.child(head).children(left_out(flow, quiet)).child(
        div()
            .id("agent-flow-nodes")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&view.stage.scroll)
            .on_click(cx.listener(|view, _, _, cx| {
                if view.stage.unpick() {
                    cx.notify();
                }
            }))
            .child(stage),
    )
}

/// Says that there is more than is drawn.
fn left_out(flow: &Flow, quiet: Hsla) -> Option<impl IntoElement + use<>> {
    let several = |count: usize, what: &str| match count {
        0 => None,
        1 => Some(format!("1 more {what}")),
        count => Some(format!("{count} more {what}s")),
    };
    let [streams, followers] = flow.left_out;
    let parts = [several(streams, "stream"), several(followers, "follower")];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    let text = (!parts.is_empty()).then(|| format!("Not drawn: {}", parts.join(" and ")))?;
    Some(
        div()
            .flex_shrink_0()
            .px(px(MARGIN))
            .pt(px(4.0))
            .text_xs()
            .text_color(quiet)
            .child(text),
    )
}

struct NodeLook {
    color: Hsla,
    glow: f32,
    picked: bool,
    faint: bool,
}

fn card(
    flow: &Arc<Flow>,
    at: usize,
    moment: i64,
    looks: &NodeLook,
    cx: &mut Context<TalkView>,
) -> impl IntoElement + use<> {
    let node = &flow.nodes[at];
    let count = flow.count(at, moment);
    let (icon, said) = match node.side {
        Side::From => ("send", "sent".to_owned()),
        Side::Stream => {
            let followers = flow.links.iter().filter(|link| link.from == at).count();
            let said = match followers {
                0 => "no one follows".to_owned(),
                1 => "1 follower".to_owned(),
                followers => format!("{followers} followers"),
            };
            ("radio", said)
        },
        // The number is of now, whatever the playhead is at.
        Side::To if node.aside > 0 => ("inbox", format!("got · {} set aside", node.aside)),
        Side::To => ("inbox", "got".to_owned()),
    };
    let from = if node.side == Side::Stream {
        None
    } else if node.package.is_empty() {
        Some(SharedString::from("This app's own, or one of yours"))
    } else {
        Some(SharedString::from(Arc::clone(&node.package)))
    };
    let theme = cx.theme();
    let line = theme.border.blend(looks.color.opacity(looks.glow));
    let clicked = key(flow, at);
    div()
        .id(("agent-flow-node", at))
        .debug_selector(move || format!("agent-flow-node-{at}"))
        .h(px(NODE))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(12.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(if looks.picked {
            looks.color
        } else {
            line
        })
        // Links end behind it.
        .bg(theme
            .background
            .blend(looks.color.opacity(0.07 + 0.16 * looks.glow)))
        .when(looks.faint, |card| card.opacity(0.35))
        .cursor_pointer()
        .hover(|card| card.border_color(looks.color))
        .child(look::icon(icon, 15.0).text_color(looks.color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(SharedString::from(Arc::clone(&node.name))),
                )
                .child(
                    div()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(said),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(17.0))
                .font_weight(FontWeight::SEMIBOLD)
                .when(count == 0, |number| {
                    number.text_color(theme.muted_foreground)
                })
                .child(count.to_string()),
        )
        .when_some(from, |card, from| {
            card.tooltip(move |window, cx| Tooltip::new(from.clone()).build(window, cx))
        })
        .on_click(cx.listener(move |view, _, window, cx| {
            view.focus.focus(window, cx);
            // Not the empty space behind it too.
            cx.stop_propagation();
            let picked = &mut view.stage.picked;
            *picked = if picked.as_ref() == Some(&clicked) {
                None
            } else {
                Some(clicked.clone())
            };
            cx.notify();
        }))
}

/// One link as it is drawn: a curve that leaves and arrives level.
struct Drawn {
    from: [f32; 2],
    to: [f32; 2],
    count: usize,
    color: Hsla,
    faint: bool,
    second: bool,
}

impl Drawn {
    /// How far to the side its handles are.
    fn bend(&self) -> f32 {
        (self.to[0] - self.from[0]) * 0.5
    }

    fn on(&self, part: f32) -> [f32; 2] {
        let rest = 1.0 - part;
        let (near, far) = (3.0 * rest * rest * part, 3.0 * rest * part * part);
        let (first, last) = (rest * rest * rest, part * part * part);
        let bend = self.bend();
        [
            first * self.from[0]
                + near * (self.from[0] + bend)
                + far * (self.to[0] - bend)
                + last * self.to[0],
            (first + near) * self.from[1] + (far + last) * self.to[1],
        ]
    }
}

/// Where the links of each node meet it, one under the other.
fn ports(flow: &Flow, wide: f32, high: f32) -> Vec<([f32; 2], [f32; 2])> {
    let mut middle = vec![0.0; flow.nodes.len()];
    for column in &flow.columns {
        let each = high / column.len().max(1) as f32;
        for (at, node) in column.iter().enumerate() {
            middle[*node] = (at as f32 + 0.5) * each;
        }
    }
    let inner = (wide - 2.0 * MARGIN).max(1.0);
    let between = (1.0 - 3.0 * WIDE) / 2.0;
    let left = |column: f32| MARGIN + inner * column * (WIDE + between);
    // In order of what is at the other end, so that they do not cross there.
    let slot = |node: usize, end: usize, out: bool| {
        let others = flow.links.iter().filter(|link| {
            if out {
                link.from == node
            } else {
                link.to == node
            }
        });
        let others = others.map(|link| {
            middle[if out {
                link.to
            } else {
                link.from
            }]
        });
        let (above, count) = others.fold((0, 0), |(above, count), other| {
            (above + usize::from(other < middle[end]), count + 1)
        });
        let room = NODE - 16.0;
        middle[node] - room / 2.0 + room * (above as f32 + 0.5) / count.max(1) as f32
    };
    flow.links
        .iter()
        .map(|link| {
            let column = match flow.nodes[link.from].side {
                Side::From => 0.0,
                _ => 1.0,
            };
            (
                [left(column) + inner * WIDE, slot(link.from, link.to, true)],
                [left(column + 1.0), slot(link.to, link.from, false)],
            )
        })
        .collect()
}

fn links(
    view: &TalkView,
    flow: &Arc<Flow>,
    colors: Vec<Hsla>,
    near: Option<Vec<bool>>,
    cx: &App,
) -> impl IntoElement + Styled + use<> {
    let flow = Arc::clone(flow);
    let at = view.moment();
    let theme = cx.theme();
    let (quiet, back, ink) = (theme.muted_foreground, theme.background, theme.foreground);
    let family = theme.font_family.clone();
    let now = Instant::now();
    let lights: Vec<(usize, f32)> = view
        .stage
        .lights
        .iter()
        .filter_map(|light| {
            let gone = now.checked_duration_since(light.leaves)?;
            (gone < HOP).then(|| (light.link, gone.as_secs_f32() / HOP.as_secs_f32()))
        })
        .collect();
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let ports = ports(&flow, bounds.size.width.into(), bounds.size.height.into());
            // By the most there will be, so that links grow as it plays.
            let most = flow.links.iter().map(|link| link.times.len()).max();
            let most = most.unwrap_or(0).max(1) as f32;
            let drawn: Vec<Drawn> = flow
                .links
                .iter()
                .zip(ports)
                .map(|(link, (from, to))| Drawn {
                    from,
                    to,
                    count: link.count(at),
                    color: colors[link.from],
                    faint: near
                        .as_ref()
                        .is_some_and(|near| !(near[link.from] && near[link.to])),
                    second: flow.nodes[link.from].side == Side::Stream,
                })
                .collect();
            let place = |[x, y]: [f32; 2]| bounds.origin + point(px(x), px(y));
            for link in &drawn {
                // One that never carried anything is there, but only just.
                let (width, color) = match link.count {
                    0 => (1.0, quiet.opacity(0.25)),
                    count => (
                        THIN + (THICK - THIN) * (count as f32 / most).sqrt(),
                        link.color.opacity(0.42),
                    ),
                };
                let mut path = PathBuilder::stroke(px(width));
                path.move_to(place(link.from));
                let bend = link.bend();
                path.cubic_bezier_to(
                    place(link.to),
                    place([link.from[0] + bend, link.from[1]]),
                    place([link.to[0] - bend, link.to[1]]),
                );
                if let Ok(path) = path.build() {
                    let light = if link.faint {
                        0.2
                    } else {
                        1.0
                    };
                    window.paint_path(path, color.opacity(light));
                }
            }
            for (link, part) in lights {
                let link = &drawn[link];
                if !link.faint {
                    shine(link, part, &place, window);
                }
            }
            let few = drawn.len() <= NUMBERED;
            let numbered = drawn
                .iter()
                .filter(|link| link.count > 0 && !link.faint && (few || near.is_some()));
            let mut numbered: Vec<_> = numbered.collect();
            numbered.sort_by(|a, b| a.from[1].total_cmp(&b.from[1]));
            // Followers' links cross on their way, so each has its number
            // where it leaves, beside those of the same stream.
            let mut beside: Option<([f32; 2], usize)> = None;
            for link in numbered {
                let part = if link.second {
                    let same = beside.filter(|(from, _)| (from[1] - link.from[1]).abs() < BESIDE);
                    let place = same.map_or(0, |(_, place)| place + 1);
                    beside = Some((link.from, place));
                    0.13 + 0.09 * (place % 6) as f32
                } else {
                    0.5
                };
                let on = place(link.on(part));
                number(link.count, on, (link.color, back, ink), &family, window, cx);
            }
        },
    )
}

/// A light at `part` of its way, with those behind it fainter.
fn shine(link: &Drawn, part: f32, place: &impl Fn([f32; 2]) -> Point<Pixels>, window: &mut Window) {
    let mut dot = |part: f32, size: f32, color: Hsla| {
        let half = point(px(size / 2.0), px(size / 2.0));
        let at = Bounds::new(
            place(link.on(part)) - half,
            gpui_kit::size(px(size), px(size)),
        );
        window.paint_quad(fill(at, color).corner_radii(px(size / 2.0)));
    };
    // Slow at both ends.
    let eased = |part: f32| {
        let part = part.clamp(0.0, 1.0);
        part * part * (3.0 - 2.0 * part)
    };
    for behind in (1..=6).rev() {
        let fades = 1.0 - behind as f32 / 7.0;
        dot(
            eased(part - behind as f32 * 0.028),
            4.0 + 4.0 * fades,
            link.color.opacity(0.5 * fades),
        );
    }
    let here = eased(part);
    dot(here, 18.0, link.color.opacity(0.25));
    dot(here, 9.0, link.color);
    dot(here, 4.0, white().opacity(0.9));
}

/// How many went along a link, on it.
fn number(
    count: usize,
    at: Point<Pixels>,
    (color, back, ink): (Hsla, Hsla, Hsla),
    family: &SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let text = count.to_string();
    let run = TextRun {
        len: text.len(),
        font: Font {
            weight: FontWeight::SEMIBOLD,
            ..font(family.clone())
        },
        color: ink,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.into(), px(11.0), &[run], None);
    let (wide, high) = (line.width + px(12.0), px(18.0));
    let box_at = at - point(wide / 2.0, high / 2.0);
    let pill = Bounds::new(box_at, size(wide, high));
    window.paint_quad(
        fill(pill, back)
            .corner_radii(px(9.0))
            .border_widths(px(1.0))
            .border_color(color.opacity(0.7)),
    );
    let text_at = box_at + point(px(6.0), px(1.0));
    let _ = line.paint(text_at, px(16.0), TextAlign::Left, None, window, cx);
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    // Not all of it: GPUI has a `test` of its own.
    use super::{Flow, HOP, Stage, near};

    fn flow(events: &str) -> Flow {
        let text = format!(
            r#"{{"from":0,"at":100,"streams":[{{"name":"a/said","by":"a"}},{{"name":"b/said","by":"b"}}],
            "follows":[{{"stream":0,"name":"log","start":1,"seen":9}}],"events":[{events}]}}"#
        );
        Flow::read(&text).unwrap()
    }

    #[test]
    fn a_light_goes_to_the_stream_and_then_to_who_was_told() {
        let flow = flow("[0,1,10],[0,2,20]");
        let mut stage = Stage::default();
        // Before the follower came.
        stage.play(&flow, 0..1);
        assert_eq!(stage.lights.len(), 1);
        let mut stage = Stage::default();
        stage.play(&flow, 1..2);
        let [first, second] = &stage.lights[..] else {
            panic!("{} lights", stage.lights.len());
        };
        assert!(second.leaves.duration_since(first.leaves) >= HOP);
        assert!(stage.moves());
    }

    #[test]
    fn many_events_at_once_are_few_lights() {
        let events: Vec<_> = (1..5000).map(|n| format!("[{},{n},50]", n % 2)).collect();
        let flow = flow(&events.join(","));
        let mut stage = Stage::default();
        stage.play(&flow, 0..flow.talk.lines.len());
        assert!(stage.lit());
        // The same links at the same moment: one light each, or nearly.
        assert!(stage.lights.len() <= 2 * flow.links.len());
    }

    #[test]
    fn a_pick_leaves_what_it_is_connected_to() {
        let flow = flow("[0,2,10],[1,1,20]");
        let named = |node: usize| {
            let near = near(&flow, node);
            let names = flow.nodes.iter().zip(near).filter(|(_, near)| *near);
            names
                .map(|(node, _)| node.name.to_string())
                .collect::<Vec<_>>()
        };
        let node = |name: &str| {
            flow.nodes
                .iter()
                .position(|node| &*node.name == name)
                .unwrap()
        };
        assert_eq!(named(node("a")), ["a", "a/said", "log"]);
        assert_eq!(named(node("log")), ["a", "a/said", "log"]);
        assert_eq!(named(node("b/said")), ["b", "b/said"]);
    }
}
