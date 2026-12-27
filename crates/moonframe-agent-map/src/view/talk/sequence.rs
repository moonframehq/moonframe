//! One chat as a sequence, beside the table: a line down for each that takes
//! part, and an arrow across for each message, growing down as it plays.

use {
    super::{TalkView, look},
    crate::talk::Column,
    gpui_kit::{component::ActiveTheme as _, prelude::FluentBuilder as _, *},
    std::sync::Arc,
};

const WIDE: f32 = 380.0;
const SIDE: f32 = 12.0;
const STEP: f32 = 42.0;
/// Where in a step its arrow is, under its words.
const ARROW: f32 = 31.0;
const HEAD: f32 = 6.0;
const WORDS: f32 = 210.0;
/// The room for the words of one message, and for those of one picked, which
/// scrolls past it.
const LEAST: f32 = 56.0;
const MOST: f32 = 200.0;

/// The middle of a column.
fn middle(column: usize, columns: usize) -> f32 {
    let each = (WIDE - 2.0 * SIDE) / columns.max(1) as f32;
    SIDE + (column as f32 + 0.5) * each
}

pub(super) fn panel(
    view: &TalkView,
    _: &mut Window,
    cx: &mut Context<TalkView>,
) -> impl IntoElement {
    let theme = cx.theme();
    let panel = div()
        .w(px(WIDE))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .border_l_1()
        .border_color(theme.border);
    let (made, sequence) = (&view.made, &view.sequence);
    let Some(subject) = view.subject.filter(|_| !sequence.steps.is_empty()) else {
        return panel;
    };
    let row = &made.rows.rows[subject];
    let line = &made.talk.lines[row.first()];
    let (words, quiet) = look::words(&made.talk, row, view.moment());
    let chat = made.talk.person(sequence.chat);
    // One picked is there in full. The last one said takes the same room
    // whatever its words, or all under it would jump as it plays.
    let picked = view.picked.as_ref();
    let picked = picked.filter(|id| row.lines.iter().any(|at| made.talk.lines[*at].id == **id));
    let said = format!("{}: {words}", look::kind(line.kind).0);
    let said = div()
        .text_xs()
        .line_height(px(18.0))
        .when(quiet, |said| said.text_color(theme.muted_foreground))
        .child(said);
    let said = match picked {
        Some(id) => div()
            // By the message, so that each begins at its top.
            .id(SharedString::from(Arc::clone(id)))
            .debug_selector(|| "agent-talk-words".into())
            .min_h(px(LEAST))
            .max_h(px(MOST))
            .overflow_y_scroll()
            .child(said)
            .into_any_element(),
        None => div()
            .h(px(LEAST))
            .overflow_hidden()
            .child(said.line_clamp(3))
            .into_any_element(),
    };
    let about = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(4.0))
        .px(px(16.0))
        .py(px(10.0))
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(SharedString::from(Arc::clone(&chat.name))),
        )
        .child(said);
    let count = sequence.columns.len();
    let each = (WIDE - 2.0 * SIDE) / count.max(1) as f32;
    let heads = sequence.columns.iter().map(|column| {
        let head = div()
            .w(px(each))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(3.0))
            .px(px(3.0))
            .text_size(px(11.0));
        let (face, name) = match column {
            Column::One(person) => {
                let person = made.talk.person(*person);
                (
                    made.look.face(person, cx),
                    SharedString::from(Arc::clone(&person.name)),
                )
            },
            Column::Others(count) => (
                div()
                    .h(px(18.0))
                    .child(look::icon("users", 15.0).text_color(theme.muted_foreground)),
                format!("{count} others").into(),
            ),
        };
        head.child(face)
            .child(div().max_w_full().truncate().child(name))
    });
    let heads = div()
        .flex()
        .flex_shrink_0()
        .px(px(SIDE))
        .py(px(8.0))
        .children(heads.collect::<Vec<_>>());
    let steps = uniform_list(
        "agent-talk-steps",
        view.steps,
        cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
            range.map(|at| step(view, at, cx)).collect::<Vec<_>>()
        }),
    )
    .track_scroll(&view.down)
    .flex_1()
    .min_h_0();
    panel.child(about).child(heads).child(steps)
}

fn step(view: &TalkView, at: usize, cx: &mut Context<TalkView>) -> AnyElement {
    let blank = || div().h(px(STEP)).w_full();
    let (made, sequence) = (&view.made, &view.sequence);
    let Some(row_at) = sequence.steps.get(at).copied() else {
        return blank().into_any_element();
    };
    let row = &made.rows.rows[row_at];
    let line = &made.talk.lines[row.first()];
    let Some((from, to)) = sequence.ends(line.from, line.to) else {
        return blank().into_any_element();
    };
    let theme = cx.theme();
    let count = sequence.columns.len();
    let color = look::group(line.kind.group(), cx);
    let quiet_line = theme.muted_foreground.opacity(0.28);
    let new = view.at.is_some() && at + 1 == view.steps && row_at + 1 == view.said;
    let far = if new {
        view.arrival()
    } else {
        1.0
    };
    let subject = view.subject == Some(row_at);
    let (a, b) = (middle(from, count), middle(to, count));
    let lines = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            for column in 0..count {
                let down = Bounds::new(at(middle(column, count), 0.0), size(px(1.0), px(STEP)));
                window.paint_quad(fill(down, quiet_line));
            }
            if from == to {
                // Its own business: a tick on its line.
                let tick = Bounds::new(at(a - 3.0, ARROW - 3.0), size(px(7.0), px(7.0)));
                return window.paint_quad(fill(tick, color).corner_radii(px(3.5)));
            }
            let way = (b - a).signum();
            let tip = a + (b - a) * far;
            let thick = if subject {
                2.5
            } else {
                1.5
            };
            let (left, right) = (a.min(tip - HEAD * way), a.max(tip - HEAD * way));
            let across = Bounds::new(
                at(left, ARROW - thick / 2.0),
                size(px((right - left).max(0.0)), px(thick)),
            );
            window.paint_quad(fill(across, color));
            let mut head = PathBuilder::fill();
            head.move_to(at(tip, ARROW));
            head.line_to(at(tip - (HEAD + 1.0) * way, ARROW - 4.0));
            head.line_to(at(tip - (HEAD + 1.0) * way, ARROW + 4.0));
            head.close();
            if let Ok(head) = head.build() {
                window.paint_path(head, color);
            }
        },
    )
    .absolute()
    .size_full();
    let (words, quiet) = look::words(&made.talk, row, view.moment());
    let left = ((a + b) / 2.0 - WORDS / 2.0).clamp(6.0, WIDE - WORDS - 6.0);
    // Over the lines, so that none runs through its letters.
    let words = div()
        .absolute()
        .left(px(left))
        .top(px(7.0))
        .w(px(WORDS))
        .flex()
        .justify_center()
        .child(
            div()
                .max_w_full()
                .px(px(4.0))
                .rounded(px(4.0))
                .bg(theme.background)
                .text_size(px(11.0))
                .line_height(px(17.0))
                .truncate()
                .when(quiet, |words| words.text_color(theme.muted_foreground))
                .when(subject, |words| words.font_weight(FontWeight::MEDIUM))
                .child(words),
        );
    blank()
        .id(("agent-talk-step", at))
        .relative()
        .cursor_pointer()
        .hover(|step| step.bg(theme.list_hover))
        .child(lines)
        .child(words.opacity(far))
        .on_click(cx.listener(move |view, _, window, cx| {
            view.focus.focus(window, cx);
            view.pick(row_at, cx);
        }))
        .into_any_element()
}
