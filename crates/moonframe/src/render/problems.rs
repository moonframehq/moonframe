//! What is drawn where something could not be: a problem in a few words, or a
//! mark in the place of one child.

use {
    super::{Cx, Place},
    gpui_kit::{
        component::{ActiveTheme as _, Icon, Sizable as _, tooltip::Tooltip},
        *,
    },
};

/// The widest a floating problem gets, and the most of its text it shows;
/// `just check` and the log have all of it.
pub(super) const PROBLEM_WIDTH: f32 = 360.;
const PROBLEM_TEXT: usize = 300;

/// A problem, kept small: a few lines at most, so a long message never
/// takes over the space it is drawn in.
pub(super) fn problem(message: String, cx: Cx) -> AnyElement {
    let theme = cx.theme();
    let mut text: String = message.chars().take(PROBLEM_TEXT).collect();
    if message.chars().count() > PROBLEM_TEXT {
        text.push('…');
    }
    div()
        .flex_shrink_0()
        .m_1()
        .px_2()
        .py_1()
        .max_h(px(72.))
        .overflow_hidden()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.danger)
        .bg(theme.background)
        .text_color(theme.danger)
        .text_xs()
        .child(text)
        .into_any_element()
}

/// A child that could not be read: an icon-sized mark in its place, with
/// what is wrong on hover, so one mistake breaks one spot and nothing moves.
pub(super) fn broken(message: &str, place: &Place, cx: Cx) -> AnyElement {
    let theme = cx.theme();
    let message = SharedString::from(message.to_owned());
    div()
        .id(place.id())
        .flex_shrink_0()
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .bg(theme.danger.opacity(0.12))
        .child(
            Icon::default()
                .path("icons/triangle-alert.svg")
                .xsmall()
                .text_color(theme.danger),
        )
        .tooltip(move |window, cx| Tooltip::new(message.clone()).build(window, cx))
        .into_any_element()
}
