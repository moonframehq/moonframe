//! What shows: a button for each group of kinds, which is also the key to
//! their colors, and one that leaves only what agents say to each other.

use {
    super::{GROUPS, TalkView, look},
    crate::talk::Group,
    gpui_kit::{
        component::{ActiveTheme as _, tooltip::Tooltip},
        prelude::FluentBuilder as _,
        *,
    },
};

pub(super) fn bar(view: &TalkView, cx: &mut Context<TalkView>) -> impl IntoElement {
    let rows = &view.made.rows;
    let groups = GROUPS.iter().zip(&rows.counts).map(|(group, count)| {
        let (group, on) = (*group, view.shown.has(*group));
        let color = look::group(group, cx);
        let dot = div().size(px(8.0)).rounded_full().bg(if on {
            color
        } else {
            color.opacity(0.3)
        });
        chip(
            look::group_name(group),
            on,
            dot.into_any_element(),
            *count,
            look::group_hint(group),
            cx,
        )
        .on_click(cx.listener(move |view, _, _, cx| {
            view.change(|shown| shown.toggle(group), cx);
        }))
    });
    let groups: Vec<_> = groups.collect();
    let between = chip(
        "Only between agents",
        view.shown.between,
        look::icon("users", 13.0)
            .text_color(cx.theme().muted_foreground)
            .into_any_element(),
        rows.between,
        "Leaves out what you say to a chat and what it answers you",
        cx,
    )
    .on_click(cx.listener(|view, _, _, cx| {
        view.change(|shown| shown.between = !shown.between, cx);
    }));
    div()
        .flex()
        .flex_shrink_0()
        .flex_wrap()
        .items_center()
        .gap_1()
        .px(px(10.0))
        .py(px(8.0))
        .border_b_1()
        .border_color(cx.theme().border)
        .children(groups)
        .child(div().flex_1())
        .child(between)
}

fn chip(
    name: &'static str,
    on: bool,
    mark: AnyElement,
    count: usize,
    hint: &'static str,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(name)
        .debug_selector(move || format!("agent-talk-{name}"))
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.0))
        .h(px(26.0))
        .px(px(9.0))
        .rounded(px(8.0))
        .cursor_pointer()
        .text_xs()
        .when(on, |chip| chip.bg(theme.muted_foreground.opacity(0.12)))
        .when(!on, |chip| chip.text_color(theme.muted_foreground))
        .hover(|chip| chip.bg(theme.muted_foreground.opacity(0.2)))
        .child(mark)
        .child(name)
        .child(
            div()
                .text_color(theme.muted_foreground)
                .child(count.to_string()),
        )
        .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
}

/// Whether anything of `groups` is left to show.
pub(super) fn hides_all(view: &TalkView) -> bool {
    GROUPS.iter().all(|group: &Group| !view.shown.has(*group))
}
