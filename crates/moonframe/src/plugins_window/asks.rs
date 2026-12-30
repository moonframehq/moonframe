//! What a plugin asks to do, as every question about one lists it: a name,
//! an icon and all it means, one under the other.

use {
    crate::packages::plugins::Ask,
    gpui_kit::{
        component::{
            Icon, Theme,
            scroll::{Scrollbar, ScrollbarMode},
        },
        *,
    },
};

/// `rows` in a box that scrolls, its bar always there where they do not fit:
/// nobody should agree without seeing that there is more to read.
pub(crate) fn boxed(rows: Vec<Div>, handle: &ScrollHandle, theme: &Theme) -> Div {
    div()
        .relative()
        .min_h_0()
        .flex()
        .flex_col()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(theme.border)
        .bg(theme.muted.opacity(0.5))
        .child(
            div()
                .id("plugins-asks")
                .debug_selector(|| "plugins-asks".to_owned())
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(handle)
                .flex()
                .flex_col()
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    if index == 0 {
                        return row;
                    }
                    row.border_t_1().border_color(theme.border)
                })),
        )
        .child(
            Scrollbar::vertical(handle)
                .id("plugins-asks-bar")
                .mode(ScrollbarMode::Always),
        )
}

/// A row for each of `asks`.
pub(crate) fn rows(asks: &[Ask], theme: &Theme) -> Vec<Div> {
    asks.iter()
        .map(|ask| row(ask.icon, ask.title, ask.what.clone(), theme))
        .collect()
}

/// One row: `what` whole, however long.
pub(crate) fn row(
    icon: &str,
    title: impl Into<SharedString>,
    what: impl Into<SharedString>,
    theme: &Theme,
) -> Div {
    div()
        .flex_none()
        .px_3()
        .py(px(10.))
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex_none()
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(theme.primary.opacity(0.14))
                .child(
                    Icon::default()
                        .path(format!("icons/{icon}.svg"))
                        .size(px(15.))
                        .text_color(theme.primary),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .text_sm()
                .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
                .child(div().text_color(theme.muted_foreground).child(what.into())),
        )
}
