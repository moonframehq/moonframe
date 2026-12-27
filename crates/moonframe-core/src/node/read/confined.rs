//! What a received mod ([`crate::received`]) may draw: elements that show
//! what it already has, and message itself.

use super::*;

/// Refuses an element that reaches past the mod.
pub(super) fn kind(kind: Element, cx: &Cx) -> Result<(), Error> {
    if allowed(kind) {
        return Ok(());
    }
    Err(cx.fail(format!(
        "a window someone sent cannot draw ui.{}",
        kind.name()
    )))
}

/// Each type is named, so a new one is decided on here before it can be
/// drawn.
pub(super) fn allowed(kind: Element) -> bool {
    match kind {
        Element::Row
        | Element::Column
        | Element::Panel
        | Element::Hsplit
        | Element::Vsplit
        | Element::Pane
        | Element::Text
        | Element::Button
        | Element::Item
        | Element::Badge
        | Element::Icon
        | Element::Line
        | Element::Paths
        | Element::RevisionTimeline
        | Element::Hatch
        | Element::Input
        // Its tiles come from the providers the app lists, never an address
        // the mod writes; `node` keeps out those that take a key.
        | Element::Map
        | Element::Markdown
        | Element::Divider
        | Element::Spacer
        // A component that keeps state, held to the same by its key.
        | Element::Instance
        | Element::Popover
        | Element::Overlay
        | Element::List => true,
        // Files, other processes, the network, code of its own and the
        // app's other mods.
        Element::Image
        | Element::Terminal
        | Element::Browser
        | Element::Document
        | Element::Video
        | Element::View
        | Element::Luau
        | Element::Region
        | Element::Mount => false,
    }
}

/// Refuses the keys that take an element it may draw past the mod.
pub(super) fn node(node: &Node, cx: &Cx) -> Result<(), Error> {
    match node {
        // Its pictures are files and addresses.
        Node::Markdown(markdown) if markdown.images => Err(cx
            .key("images")
            .fail("a window someone sent shows no images")),
        // A key is an account's, and could tell whose window this is.
        Node::Map(map) if map.key.is_some() || map.provider.source().key => Err(cx
            .key("provider")
            .fail("a window someone sent draws maps without a key only")),
        // An address bar loads pages before any message is checked.
        Node::Input(input) if input.browser.is_some() => Err(cx
            .key("browser")
            .fail("a window someone sent drives no browser")),
        // A drag stays inside the window (see `entries::carries_to`), but a
        // file handed to the system would leave it.
        Node::Stack(stack)
            if stack.pointer.as_ref().is_some_and(|pointer| {
                pointer
                    .carry
                    .as_ref()
                    .and_then(|carry| carry.get("file_drag"))
                    .and_then(Data::as_bool)
                    == Some(true)
            }) =>
        {
            Err(cx
                .key("carry")
                .fail("nothing can be dragged out of a window someone sent"))
        },
        // Files hovered over it would have the app's file browser open a
        // folder and copy them where the window says.
        Node::Stack(stack)
            if stack.pointer.as_ref().is_some_and(|pointer| {
                pointer.to.as_deref() == Some("browser")
                    && pointer
                        .drop
                        .as_ref()
                        .is_some_and(|drop| drop.get("drop_into").is_some())
            }) =>
        {
            Err(cx
                .key("drop")
                .fail("a window someone sent picks no folder for files"))
        },
        _ => Ok(()),
    }
}
