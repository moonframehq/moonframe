//! What is drawn over the window for its agents.

use {
    super::{Agent, GLIDE, Hold, RING, held, looks},
    crate::app::MoonframeApp,
    gpui_kit::{component::ActiveTheme as _, prelude::FluentBuilder as _, *},
    std::time::Instant,
};

const POINTER: Pixels = px(26.);
/// Where the icon's tip is in it.
const TIP: Pixels = px(3.5);
/// How far from the tip its words are, and the most room they take.
const BESIDE: Pixels = px(20.);
const SAID_WIDE: Pixels = px(280.);
const SAID_HIGH: Pixels = px(130.);
/// How far what is said of an element is from it, unless it is taller than
/// that.
const CLEAR: Pixels = px(12.);
const TALL: Pixels = px(120.);
/// How many rings a glow is, and how wide each.
const GLOWS: usize = 18;
const GLOW_STEP: Pixels = px(1.);
/// How far the outline is from the element.
const OUT: Pixels = px(3.);
/// How far a pill is from the view's top or foot, how much of its height it
/// takes with some room, and how wide it may be.
const PILL_IN: Pixels = px(16.);
const PILL_ROW: Pixels = px(40.);
const PILL_WIDE: Pixels = px(360.);
/// How far a click's ring spreads.
const SPREAD: f32 = 12.;

impl MoonframeApp {
    /// The agents at work in `window`, over all of it; none draws nothing.
    pub(crate) fn presence_layer(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let home = self.home(window);
        if !self.presence.is_in(home) {
            return None;
        }
        let still = cx.reduce_motion();
        let now = Instant::now();
        let mut moving = false;
        let mut drawn: Vec<AnyElement> = Vec::new();
        let mut pills = Vec::new();
        for agent in (self.presence.agents.borrow().iter()).filter(|agent| agent.home == home) {
            let hold = held::of(&agent.who);
            let looks = looks::of(&agent.who);
            let color = looks.hsla(cx.theme().is_dark());
            if hold.is_none() {
                moving |= !still && agent.moves(now);
                drawn.extend(agent.outline(color, now, still, cx));
            }
            let size = window.viewport_size();
            // One held before its element was drawn here is let go on here too.
            let whole = Bounds::new(Point::default(), size);
            // One that only points does nothing there is to pause.
            let works = hold.is_some() || agent.points.is_none();
            if let Some(area) = agent.area.or(hold.map(|_| whole)).filter(|_| works) {
                let at = clear(area, agent.pill_on_top, size, &mut pills);
                drawn.push(agent.pill(at, area.size.width, &looks, color, hold, cx));
            }
            if hold.is_none() {
                drawn.extend(agent.pointer(&looks, color, now, size, cx));
            }
        }
        if moving {
            window.request_animation_frame();
        }
        let presence = self.presence.clone();
        // Drawn with the topmost layers, so after all they are over: only
        // then is every element's place known.
        let settle = canvas(
            move |_, window, _| {
                if presence.settle(home, still) {
                    window.request_animation_frame();
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_0();
        Some(
            deferred(div().absolute().inset_0().children(drawn).child(settle))
                .with_priority(crate::render::TOAST_LAYER)
                .into_any_element(),
        )
    }
}

/// Where a pill of the view `area` goes, as the middle of its top edge: past
/// those `taken`, so that each agent's buttons can be reached. Further into
/// the view first, then the other way, then beside those, never out of the
/// `window` while that has room.
fn clear(
    area: Bounds<Pixels>,
    on_top: bool,
    window: Size<Pixels>,
    taken: &mut Vec<Point<Pixels>>,
) -> Point<Pixels> {
    let last = (window.height - PILL_ROW).max(px(0.));
    let (first, step) = if on_top {
        (area.top() + PILL_IN, PILL_ROW)
    } else {
        (area.bottom() - PILL_IN - PILL_ROW + px(4.), -PILL_ROW)
    };
    let first = point(area.center().x, first.max(px(0.)).min(last));
    let rows = (window.height / PILL_ROW) as i32 + 1;
    let columns = (window.width / PILL_WIDE) as i32 + 1;
    let ways = |count: i32| (1..=count).flat_map(|n| [n, -n]);
    let free = |at: &Point<Pixels>| {
        let near = |other: &Point<Pixels>| {
            (other.x - at.x).abs() < PILL_WIDE && (other.y - at.y).abs() < PILL_ROW
        };
        !taken.iter().any(near)
    };
    let inside = |at: &Point<Pixels>| {
        let beside = at.x != first.x;
        let half = PILL_WIDE / 2.;
        (px(0.)..=last).contains(&at.y) && !(beside && (at.x < half || at.x > window.width - half))
    };
    let found = std::iter::once(0)
        .chain(ways(columns))
        .flat_map(|column| {
            let further = (0..=rows).chain((1..=rows).map(|row| -row));
            further.map(move |row| first + point(PILL_WIDE * column as f32, step * row as f32))
        })
        .find(|at| inside(at) && free(at))
        .unwrap_or(first);
    taken.push(found);
    found
}

impl Agent {
    fn moves(&self, now: Instant) -> bool {
        self.glide.is_some_and(|glide| glide.moves(now))
            || self
                .acted
                .is_some_and(|acted| now.saturating_duration_since(acted) < RING)
            || self.arriving(now) < 1.
            || self
                .points
                .as_ref()
                .is_some_and(|points| points.breathes(now))
    }

    /// How far its outline has faded in, from 0 to 1.
    fn arriving(&self, now: Instant) -> f32 {
        self.glide.map_or(1., |glide| {
            let past = now.saturating_duration_since(glide.since).as_secs_f32();
            (past / GLIDE.as_secs_f32()).min(1.)
        })
    }

    /// The outline of the element, and the ring of a click on it: painted, as
    /// a box for each ring would be laid out in every frame.
    fn outline(&self, color: Hsla, now: Instant, still: bool, cx: &App) -> Option<AnyElement> {
        let (bounds, corners) = self.outlined?;
        let clear = Hsla::transparent_black();
        let ring = |out: Pixels, width: Pixels, color: Hsla, inside: Hsla| {
            // A square corner stays square, a pill stays one.
            let most = bounds.size.width.min(bounds.size.height) / 2.;
            let round = |radius: Pixels| {
                if radius > px(0.) {
                    radius.min(most) + out
                } else {
                    px(4.)
                }
            };
            let corners = Corners {
                top_left: round(corners.top_left),
                top_right: round(corners.top_right),
                bottom_right: round(corners.bottom_right),
                bottom_left: round(corners.bottom_left),
            };
            let edges = Edges::all(width);
            quad(
                bounds.dilate(out),
                corners,
                inside,
                edges,
                color,
                BorderStyle::Solid,
            )
        };
        let shown = if still {
            1.
        } else {
            self.arriving(now)
        };
        let edge = cx.theme().background.opacity(shown);
        // Rings that fade outwards, as a shadow would also cover the element.
        let bright = self.points.as_ref().map(|points| points.glow(now, still));
        let glow = bright.into_iter().flat_map(|bright| {
            (0..GLOWS).rev().map(move |n| {
                let left = 1. - n as f32 / GLOWS as f32;
                (n, 0.8 * bright * shown * left * left)
            })
        });
        let mut rings: Vec<PaintQuad> = glow
            .map(|(n, alpha)| {
                let out = OUT + GLOW_STEP * (n + 1) as f32;
                ring(out, GLOW_STEP, color.opacity(alpha), clear)
            })
            .collect();
        rings.extend([
            // A thin edge of the window's color, for a like-colored element.
            ring(OUT + px(1.), px(1.), edge, clear),
            ring(
                OUT,
                px(2.),
                color.opacity(shown),
                color.opacity(0.1 * shown),
            ),
        ]);
        let past = self.acted.map(|acted| now.saturating_duration_since(acted));
        if let Some(past) = past.filter(|past| *past < RING && !still) {
            let t = past.as_secs_f32() / RING.as_secs_f32();
            let color = color.opacity(0.7 * (1. - t));
            rings.push(ring(OUT + px(SPREAD * t), px(2.), color, clear));
        }
        let paint = move |_: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
            for ring in rings {
                window.paint_quad(ring);
            }
        };
        Some(
            canvas(|_, _, _| (), paint)
                .absolute()
                .size_0()
                .into_any_element(),
        )
    }

    fn pointer(
        &self,
        looks: &looks::Looks,
        color: Hsla,
        now: Instant,
        window: Size<Pixels>,
        cx: &App,
    ) -> Option<AnyElement> {
        let at = self.glide?.at(now);
        let says = self.points.as_ref().and_then(|points| points.says.clone());
        let theme = cx.theme();
        let (front, edge) = looks.icons();
        let drawn = |path: String, color: Hsla| {
            svg()
                .path(path)
                .absolute()
                .top_0()
                .left_0()
                .size(POINTER)
                .text_color(color)
        };
        // Its words go where the window has room for them.
        let leftward = at.x > window.width - SAID_WIDE - BESIDE;
        // What is said of an element leaves it to be seen.
        let clear = says.as_ref().and(self.outlined).zip(self.glide);
        let clear = clear.filter(|((element, _), _)| element.size.height <= TALL);
        let (below, above) = clear.map_or((BESIDE, BESIDE), |((element, _), glide)| {
            let top = glide.to.y - TIP;
            (
                (element.bottom() + CLEAR - top).max(BESIDE),
                (top + POINTER - element.top() + CLEAR).max(BESIDE),
            )
        });
        let upward = at.y - TIP + below + SAID_HIGH > window.height;
        let words = div()
            .absolute()
            .map(|words| {
                if leftward {
                    words.right(BESIDE).items_end()
                } else {
                    words.left(BESIDE).items_start()
                }
            })
            .map(|words| {
                if upward {
                    words.bottom(above)
                } else {
                    words.top(below)
                }
            })
            .flex()
            .flex_col()
            .gap_1();
        let pointer = div()
            .absolute()
            .left(at.x - TIP)
            .top(at.y - TIP)
            .size(POINTER)
            .child(drawn(edge, theme.background))
            .child(drawn(front, color))
            .child(
                words
                    .child(
                        div()
                            .px_2()
                            .py(px(1.))
                            .rounded_full()
                            .border_1()
                            .border_color(theme.background)
                            .bg(color)
                            .text_color(theme.background)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .whitespace_nowrap()
                            .child(looks.name.clone()),
                    )
                    .children(says.map(|says| {
                        // As wide as a short line, and no wider than fits.
                        let wide = px(6.6 * says.chars().count() as f32 + 28.);
                        div()
                            .w(wide.min(SAID_WIDE))
                            .px_3()
                            .py_2()
                            .rounded(theme.radius)
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.popover)
                            .text_color(theme.popover_foreground)
                            .text_sm()
                            .shadow_md()
                            .child(says)
                    })),
            );
        Some(pointer.into_any_element())
    }

    /// Who is at work, at the foot of the view they work in, or its
    /// top.
    fn pill(
        &self,
        at: Point<Pixels>,
        room: Pixels,
        looks: &looks::Looks,
        color: Hsla,
        hold: Option<Hold>,
        cx: &mut Context<MoonframeApp>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted, hover, border) = (theme.muted_foreground, theme.secondary, theme.border);
        let (back, front) = (theme.popover, theme.popover_foreground);
        let said = match hold {
            None => format!("{} is using this", looks.name),
            Some(Hold::Paused) => format!("{} is paused", looks.name),
            Some(Hold::Stopped) => format!("{} is stopped", looks.name),
        };
        let button = |label: &'static str, to: Option<Hold>| {
            let who = self.who.clone();
            div()
                .id(SharedString::from(format!("agent-{label}-{who}")))
                .debug_selector(move || format!("agent-{label}"))
                .px_2()
                .py(px(2.))
                .rounded_full()
                .cursor_pointer()
                .text_color(muted)
                .hover(move |style| style.bg(hover).text_color(front))
                .child(label)
                .on_click(cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.hold_agent(&who, to, cx);
                }))
        };
        let buttons = match hold {
            None => vec![
                button("Pause", Some(Hold::Paused)),
                button("Stop", Some(Hold::Stopped)),
            ],
            Some(Hold::Paused) => vec![button("Resume", None), button("Stop", Some(Hold::Stopped))],
            Some(Hold::Stopped) => vec![button("Allow", None)],
        };
        let place = self.pill.clone();
        let pill = div()
            .relative()
            .flex()
            .items_center()
            .gap_1()
            .pl_3()
            .pr_1()
            .py_1()
            .rounded_full()
            .border_1()
            .border_color(border)
            .bg(back)
            .text_color(front)
            .text_sm()
            .shadow_md()
            .whitespace_nowrap()
            .occlude()
            .child(
                div()
                    .size(px(8.))
                    .mr_1()
                    .rounded_full()
                    .bg(color)
                    .when(hold.is_some(), |dot| dot.bg(color.opacity(0.4))),
            )
            .child(div().mr_1().child(said))
            .children(buttons)
            .child(
                canvas(
                    move |bounds, _, _| place.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(crate::browser::cover());
        div()
            .absolute()
            .left(at.x - room / 2.)
            .top(at.y)
            .w(room)
            .flex()
            .justify_center()
            .child(pill)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use {
        super::{PILL_ROW, PILL_WIDE, clear},
        gpui_kit::{Bounds, point, px, size},
    };

    #[test]
    fn pills_stay_in_the_window_and_apart_while_there_is_room() {
        let window = size(px(1200.), px(800.));
        let short = Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(150.)));
        let foot = Bounds::new(point(px(700.), px(700.)), size(px(500.), px(100.)));
        for (area, on_top) in [(short, false), (short, true), (foot, false), (foot, true)] {
            let mut taken = Vec::new();
            for _ in 0..30 {
                let at = clear(area, on_top, window, &mut taken);
                assert!(at.y >= px(0.) && at.y + PILL_ROW <= window.height, "{at:?}");
                assert!(at.x > px(0.) && at.x < window.width, "{at:?}");
            }
            for (n, at) in taken.iter().enumerate() {
                assert!(
                    taken[n + 1..].iter().all(|other| {
                        (at.x - other.x).abs() >= PILL_WIDE || (at.y - other.y).abs() >= PILL_ROW
                    }),
                    "{at:?} is covered"
                );
            }
        }
        // More than fit still end up where they can be seen.
        let small = size(px(300.), px(60.));
        let mut taken = Vec::new();
        for _ in 0..5 {
            let at = clear(short, false, small, &mut taken);
            assert!(at.y >= px(0.) && at.y + PILL_ROW <= small.height, "{at:?}");
        }
    }
}
