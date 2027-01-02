//! What a replay of a window shows in place of a terminal, a page or anything
//! else that would run or load something to be drawn.

use {
    super::Cx,
    gpui_kit::{component::ActiveTheme as _, prelude::*, *},
    moonframe_core::Node,
};

/// What stands in for `node`, if drawing it would start something.
pub(super) fn in_place_of(node: &Node, cx: Cx) -> Option<AnyElement> {
    let name = match node {
        Node::Browser(_) => "A web page",
        Node::Machine(_) => "Another computer",
        Node::Terminal(_) => "A terminal",
        Node::Video(_) => "A video",
        Node::View(_) => "A view of the app",
        _ => return None,
    };
    let theme = cx.theme();
    let held = div()
        .flex()
        .flex_1()
        .size_full()
        .min_w_0()
        .min_h_0()
        .items_center()
        .justify_center()
        .bg(theme.muted)
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(format!("{name} was here"));
    Some(held.into_any_element())
}
