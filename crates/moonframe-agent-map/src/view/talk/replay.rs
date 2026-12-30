//! The bar under it: play, the moment shown, and the day to drag along.

use {
    super::{BARS, GROUPS, TalkView, look},
    chrono::{DateTime, Local, TimeZone, Timelike as _},
    gpui_kit::{
        component::{ActiveTheme as _, tooltip::Tooltip},
        prelude::FluentBuilder as _,
        *,
    },
    std::sync::Arc,
};

const HIGH: f32 = 76.0;
/// Where the bars stand, with the hours under them.
const FOOT: f32 = 46.0;
const HOUR: i64 = 60 * 60 * 1000;
/// Past so many days a time is cut at midnight alone, and past so many a day is
/// a date.
const HOURLY: i64 = 2 * 24 * HOUR;
const WEEKDAYS: i64 = 8 * 24 * HOUR;
/// The least there is from one time under the bars to the next.
const APART: f32 = 46.0;

fn local(at: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(at).single()
}

/// `10:20 AM`, with the day before it when that is not `now`'s.
pub(super) fn clock(at: i64, now: i64) -> String {
    let (Some(at), Some(now)) = (local(at), local(now)) else {
        return String::new();
    };
    let days = (now.date_naive() - at.date_naive()).num_days();
    let how = match days {
        0 => "%-I:%M %p",
        // The same weekday a week ago is another.
        -6..=6 => "%a %-I:%M %p",
        _ => "%b %-d, %-I:%M %p",
    };
    at.format(how).to_string()
}

pub(super) fn bar(view: &TalkView, cx: &mut Context<TalkView>) -> impl IntoElement {
    let theme = cx.theme();
    let playing = view.is_playing();
    let live = view.at.is_none();
    let (now, hint) = if playing {
        ("pause", "Pause")
    } else {
        (
            "play",
            if view.made.flow.is_some() {
                "Play the events again"
            } else {
                "Play the day again"
            },
        )
    };
    let play = div()
        .id("agent-talk-play")
        .debug_selector(|| "agent-talk-play".into())
        .size(px(36.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .bg(theme.primary)
        .hover(|play| play.bg(theme.primary_hover))
        .child(look::icon(now, 16.0).text_color(theme.primary_foreground))
        .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
        .on_click(cx.listener(|view, _, window, cx| {
            view.focus.focus(window, cx);
            view.play(!view.is_playing(), cx);
        }));
    let at = clock(view.moment(), view.made.talk.at);
    // While nothing is said nothing is read, so this may be a while ago.
    let (time, state) = if live {
        ("Now".to_owned(), format!("Updated {at}"))
    } else if playing {
        (at, "Replay".to_owned())
    } else {
        (at, "Paused".to_owned())
    };
    let time = div()
        .w(px(if view.made.flow.is_some() {
            124.0
        } else {
            104.0
        }))
        .flex_shrink_0()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(time),
        )
        .child(
            div()
                .text_xs()
                .whitespace_nowrap()
                .text_color(theme.muted_foreground)
                .child(state),
        );
    let speeds = [1, 2, 4].map(|speed| {
        small(
            ("agent-talk-speed", speed as usize),
            view.speed == speed,
            cx,
        )
        .child(format!("{speed}×"))
        .on_click(cx.listener(move |view, _, _, cx| view.set_speed(speed, cx)))
    });
    let skip = small("agent-talk-skip", view.skip, cx)
        .child("Skip quiet hours")
        .on_click(cx.listener(|view, _, _, cx| view.set_skip(!view.skip, cx)));
    let back = small("agent-talk-live", live, cx)
        .child("Live")
        .on_click(cx.listener(|view, _, _, cx| view.live(cx)));
    div()
        .h(px(HIGH))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(14.0))
        .border_t_1()
        .border_color(theme.border)
        .child(play)
        .child(time)
        .child(track(view, cx))
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(4.0))
                .child(div().flex().gap(px(2.0)).children(speeds).child(back))
                .child(skip),
        )
}

fn small(id: impl Into<ElementId>, on: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(24.0))
        .px(px(8.0))
        .rounded(px(7.0))
        .cursor_pointer()
        .text_xs()
        .when(on, |small| small.bg(theme.muted_foreground.opacity(0.14)))
        .when(!on, |small| small.text_color(theme.muted_foreground))
        .hover(|small| small.bg(theme.muted_foreground.opacity(0.2)))
}

fn track(view: &TalkView, cx: &mut Context<TalkView>) -> impl IntoElement {
    let (kept, over) = (view.track.clone(), cx.entity());
    let made = Arc::clone(&view.made);
    let theme = cx.theme();
    let (ink, quiet, accent) = (theme.foreground, theme.muted_foreground, theme.primary);
    let hues: Vec<Hsla> = GROUPS.iter().map(|group| look::group(*group, cx)).collect();
    let (from, end) = (made.talk.from, made.talk.at);
    let long = (end - from).max(1) as f64;
    let part = move |at: i64| (((at - from) as f64 / long) as f32).clamp(0.0, 1.0);
    let head = part(view.moment());
    let painted = canvas(
        move |bounds, _, _| kept.set(bounds),
        move |bounds, (), window, cx| {
            let wide = f32::from(bounds.size.width);
            let quad = |x: f32, y: f32, w: f32, h: f32| {
                Bounds::new(bounds.origin + point(px(x), px(y)), size(px(w), px(h)))
            };
            let each = wide / BARS as f32;
            window.paint_layer(|window| {
                for (at, bar) in made.bars.iter().enumerate() {
                    let light = if (at as f32) < head * BARS as f32 {
                        1.0
                    } else {
                        0.28
                    };
                    let mut y = FOOT;
                    for (count, hue) in bar.iter().zip(&hues).filter(|(count, _)| **count > 0) {
                        // By its root, or one busy bar flattens the others.
                        let all = bar.iter().sum::<usize>() as f32;
                        let tall = (all / made.most.max(1) as f32).sqrt() * (FOOT - 8.0);
                        let tall = (tall * *count as f32 / all).max(1.0);
                        y -= tall;
                        let bar = quad(at as f32 * each, y, (each - 1.0).max(1.0), tall);
                        window.paint_quad(fill(bar, hue.opacity(light)));
                    }
                }
                window.paint_quad(fill(quad(0.0, FOOT, wide, 2.0), quiet.opacity(0.25)));
                window.paint_quad(fill(quad(0.0, FOOT, wide * head, 2.0), accent));
            });
            let mut free = 0.0;
            for at in hours(from, end, &Local) {
                let x = part(at) * wide;
                if x < free {
                    continue;
                }
                free = x + APART;
                write((at, end - from), x, wide, bounds, quiet, window, cx);
            }
            let x = head * wide;
            window.paint_quad(fill(quad(x - 0.75, 4.0, 1.5, FOOT - 2.0), ink));
            let knob = quad(x - 5.0, FOOT - 4.0, 10.0, 10.0);
            window.paint_quad(fill(knob, accent).corner_radii(px(5.0)));
            listen(&over, window);
        },
    )
    .size_full();
    div()
        .id("agent-talk-track")
        .debug_selector(|| "agent-talk-track".into())
        .flex_1()
        .min_w(px(80.0))
        .h(px(66.0))
        .cursor(CursorStyle::ResizeLeftRight)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|view, event: &MouseDownEvent, window, cx| {
                view.focus.focus(window, cx);
                cx.stop_propagation();
                view.scrubbing = true;
                scrub(view, event.position, cx);
            }),
        )
        .child(painted)
}

/// The times it is cut at: every six hours, or each day of many, by the clock of `zone`, whose
/// hours may begin at half past or a quarter to the world's.
fn hours<Z: TimeZone>(from: i64, end: i64, zone: &Z) -> impl Iterator<Item = i64> {
    let begun = |at: i64| {
        let at = zone.timestamp_millis_opt(at).single()?;
        Some((at.hour(), at.minute() * 60 + at.second()))
    };
    let past = begun(from).map_or(0, |(_, seconds)| i64::from(seconds) * 1000);
    let first = from - from.rem_euclid(1000) - past + HOUR;
    let each = if end - from > HOURLY {
        24
    } else {
        6
    };
    let whole =
        move |at: &i64| begun(*at).is_some_and(|(hour, past)| hour % each == 0 && past == 0);
    (0..)
        .map(move |hour| first + hour * HOUR)
        .take_while(move |at| *at < end)
        .filter(whole)
}

/// Writes the time `at` of `long` milliseconds.
fn write(
    (at, long): (i64, i64),
    x: f32,
    wide: f32,
    bounds: Bounds<Pixels>,
    color: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(when) = local(at) else {
        return;
    };
    let text = match when.hour() {
        0 if long > WEEKDAYS => when.format("%b %-d").to_string(),
        0 => when.format("%a").to_string(),
        12 => "Noon".to_owned(),
        _ => when.format("%-I %p").to_string(),
    };
    let run = TextRun {
        len: text.len(),
        font: font(cx.theme().font_family.clone()),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(text.into(), px(10.5), &[run], None);
    let half = f32::from(line.width) / 2.0;
    let left = (x - half).clamp(0.0, (wide - 2.0 * half).max(0.0));
    let at = bounds.origin + point(px(left), px(FOOT + 7.0));
    let _ = line.paint(at, px(13.0), TextAlign::Left, None, window, cx);
}

fn scrub(view: &mut TalkView, at: Point<Pixels>, cx: &mut Context<TalkView>) {
    let (track, talk) = (view.track.get(), &view.made.talk);
    let part = f32::from(at.x - track.left()) / f32::from(track.size.width).max(1.0);
    let long = (talk.at - talk.from) as f64;
    let at = talk.from + (long * f64::from(part.clamp(0.0, 1.0))) as i64;
    view.seek(at, cx);
}

/// Carries a drag on outside the bar too.
fn listen(view: &Entity<TalkView>, window: &mut Window) {
    let moves = view.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble && moves.read(cx).scrubbing {
            moves.update(cx, |view, cx| scrub(view, event.position, cx));
        }
    });
    let ups = view.clone();
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble && ups.read(cx).scrubbing {
            ups.update(cx, |view, _| view.scrubbing = false);
        }
    });
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    // Not all of it: GPUI has a `test` of its own.
    use {
        super::{HOUR, hours},
        chrono::{FixedOffset, TimeZone as _, Timelike as _},
    };

    #[test]
    fn the_day_is_cut_at_whole_hours_of_the_user_s_clock() {
        let minute = HOUR / 60;
        // London, New Delhi, Kathmandu and St. John's.
        for offset in [0, 330, 345, -210] {
            let zone = FixedOffset::east_opt(offset * 60).unwrap();
            let from = 1_798_000_000_123;
            let cuts: Vec<i64> = hours(from, from + 24 * HOUR, &zone).collect();
            assert_eq!(cuts.len(), 4, "{offset}");
            for cut in cuts {
                let at = zone.timestamp_millis_opt(cut).unwrap();
                assert_eq!((at.hour() % 6, at.minute(), at.second()), (0, 0, 0));
                assert_eq!((cut + i64::from(offset) * minute) % (6 * HOUR), 0);
            }
        }
    }
}
