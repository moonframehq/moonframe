//! The table: every message by the playhead, the newest first.

use {
    super::{TalkView, filters, look},
    crate::talk::Person,
    gpui_kit::{component::ActiveTheme as _, prelude::FluentBuilder as _, *},
    std::sync::Arc,
};

pub(super) const ROW: f32 = 32.0;
const TIME: f32 = 88.0;
const KIND: f32 = 92.0;

pub(super) fn table(view: &TalkView, cx: &mut Context<TalkView>) -> impl IntoElement {
    let theme = cx.theme();
    let count = view.said;
    let empty = (count == 0).then(|| {
        let why = if !view.given || view.making.is_some() {
            "Reading what your agents said…"
        } else if filters::hides_all(view) {
            "All kinds are hidden."
        } else if view.made.rows.rows.is_empty() {
            "Nothing was said in the last day."
        } else {
            "Nothing had been said by then."
        };
        div()
            .p(px(18.0))
            .text_color(theme.muted_foreground)
            .child(why)
    });
    let title = |name: &'static str| div().truncate().child(name);
    let head = cells([
        title("Time"),
        title("From"),
        title("To"),
        title("Kind"),
        title("Message"),
    ])
    .text_xs()
    .text_color(theme.muted_foreground)
    .px(px(18.0));
    let rows = uniform_list(
        "agent-talk-rows",
        count,
        cx.processor(|view, range: std::ops::Range<usize>, _, cx| {
            // The newest is the first.
            let last = view.said;
            let shown = range.filter_map(|at| last.checked_sub(at + 1));
            shown.map(|row| message(view, row, cx)).collect::<Vec<_>>()
        }),
    )
    .track_scroll(&view.list)
    .flex_1()
    .min_h_0();
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(head)
        .children(empty)
        .child(rows)
}

fn message(view: &TalkView, at: usize, cx: &mut Context<TalkView>) -> AnyElement {
    let made = Arc::clone(&view.made);
    let Some(row) = made.rows.rows.get(at) else {
        return div().h(px(ROW)).into_any_element();
    };
    let theme = cx.theme();
    let line = &made.talk.lines[row.first()];
    let (word, icon) = look::kind(line.kind);
    let color = look::group(line.kind.group(), cx);
    let (words, quiet) = look::words(&made.talk, row, view.moment());
    let person = |person: usize| {
        let person: &Person = made.talk.person(person);
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .min_w_0()
            .child(made.look.face(person, cx))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(Arc::clone(&person.name))),
            )
    };
    let picked = view.picked.as_ref();
    let picked = picked.is_some_and(|id| row.lines.iter().any(|at| made.talk.lines[*at].id == *id));
    // The last one, while the day plays, stands out as it comes.
    let new = view.at.is_some() && at + 1 == view.said;
    let arrival = if new {
        view.arrival()
    } else {
        1.0
    };
    let several = row.said(&made.talk, view.moment()) > 1;
    let to = if line.from == line.to || several && line.kind == crate::talk::Kind::Start {
        div()
    } else {
        person(line.to)
    };
    let inner = cells([
        div()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(super::replay::clock(line.at, made.talk.at)),
        person(line.from),
        to,
        div()
            .flex()
            .items_center()
            .gap(px(5.0))
            .text_xs()
            .text_color(color)
            .child(look::icon(icon, 13.0).text_color(color))
            .child(word),
        div()
            .flex()
            .items_center()
            .gap(px(5.0))
            .min_w_0()
            .when(quiet, |cell| cell.text_color(theme.muted_foreground))
            .when(line.sealed, |cell| {
                cell.child(look::icon("lock", 12.0).text_color(theme.muted_foreground))
            })
            .child(div().min_w_0().truncate().child(words)),
    ])
    .px(px(10.0))
    .rounded(px(8.0));
    div()
        .id(("agent-talk-row", at))
        .debug_selector(move || format!("agent-talk-row-{at}"))
        .w_full()
        .h(px(ROW))
        .px(px(8.0))
        .opacity(arrival)
        .child(
            inner
                .cursor_pointer()
                .when(new, |row| row.bg(color.opacity(0.1)))
                .when(picked, |row| row.bg(theme.primary.opacity(0.14)))
                .when(!picked && !new, |row| {
                    row.hover(|row| row.bg(theme.list_hover))
                }),
        )
        .on_click(cx.listener(move |view, _, window, cx| {
            view.focus.focus(window, cx);
            view.pick(at, cx);
        }))
        .into_any_element()
}

fn cells([time, from, to, kind, words]: [Div; 5]) -> Div {
    let flex = |cell: Div, part: f32| {
        let mut cell = cell.min_w_0().overflow_hidden();
        cell.style().flex_grow = Some(part);
        cell.style().flex_shrink = Some(1.0);
        cell.style().flex_basis = Some(px(0.0).into());
        cell
    };
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(10.0))
        .w_full()
        .h(px(ROW))
        .child(time.w(px(TIME)).flex_shrink_0())
        .child(flex(from, 1.0))
        .child(flex(to, 1.0))
        .child(kind.w(px(KIND)).flex_shrink_0())
        .child(flex(words, 2.4))
}
