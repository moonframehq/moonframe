//! What a component may draw and send: plain elements, up to its element
//! budget, and data of a bounded size.

use {
    super::MAX_NODES,
    crate::{Data, Node},
};

/// Refuses a tree over [`MAX_NODES`] elements, or one holding an element
/// that reaches past the component: a shell, a page, a file or a remote
/// image, another mod, a region, a host view, or a list (whose rows the
/// host asks the mod for), or an input that is a browser's address bar;
/// or anything that sends without the person using it (see `walk`).
pub(super) fn tree(node: &Node) -> Result<(), String> {
    let mut count = 0;
    walk(node, &mut count)
}

fn walk(node: &Node, count: &mut usize) -> Result<(), String> {
    *count += 1;
    if *count > MAX_NODES {
        return Err(format!(
            "draws more than {MAX_NODES} elements; a ui.luau component may draw {MAX_NODES}"
        ));
    }
    let all =
        |nodes: &[Node], count: &mut usize| nodes.iter().try_for_each(|node| walk(node, count));
    if let Some(what) = on_its_own(node) {
        return Err(format!(
            "a ui.luau component may not use `{what}`: it sends without the person using a control"
        ));
    }
    match node {
        Node::Stack(stack) => all(&stack.children, count),
        Node::Panel(panel) => {
            all(&panel.actions, count)?;
            all(&panel.children, count)
        },
        Node::Split(split) => split
            .panes
            .iter()
            .try_for_each(|pane| all(&pane.children, count)),
        Node::Popover(popover) => {
            all(&popover.anchor, count)?;
            walk(&popover.content, count)
        },
        Node::Overlay(overlay) => walk(&overlay.content, count),
        Node::Markdown(markdown) if markdown.images => {
            Err("a ui.luau component's markdown shows no images".to_owned())
        },
        // An address bar loads pages in its `ui.browser`, wherever `to`
        // points, before any message is checked.
        Node::Input(input) if input.browser.is_some() => {
            Err("a ui.luau component's input is no browser's address bar".to_owned())
        },
        Node::Text(_)
        | Node::Button(_)
        | Node::Item(_)
        | Node::Badge(_)
        | Node::Icon(_)
        | Node::Line(_)
        | Node::Paths(_)
        | Node::Cells(_)
        | Node::RevisionTimeline(_)
        | Node::Hatch(_)
        | Node::Progress(_)
        | Node::Input(_)
        | Node::Markdown(_)
        | Node::Divider
        | Node::Spacer
        | Node::Problem(_) => Ok(()),
        Node::Image(_)
        | Node::Map(_)
        | Node::Terminal(_)
        | Node::Browser(_)
        | Node::Document(_)
        | Node::Video(_)
        | Node::Machine(_)
        | Node::View(_)
        | Node::Luau(_)
        | Node::Region(_)
        | Node::Mount(_)
        | Node::Instance(_)
        | Node::List(_) => Err(format!(
            "a ui.luau component cannot draw ui.{}",
            element_name(node)
        )),
    }
}

fn element_name(node: &Node) -> &'static str {
    match node {
        Node::Image(_) => "image",
        Node::Map(_) => "map",
        Node::Terminal(_) => "terminal",
        Node::Browser(_) => "browser",
        Node::Document(_) => "document",
        Node::Video(_) => "video",
        Node::Machine(_) => "machine",
        Node::View(_) => "view",
        Node::Luau(_) => "luau",
        Node::Region(_) => "region",
        Node::Mount(_) | Node::Instance(_) => "mount",
        Node::List(_) => "list",
        _ => "element",
    }
}

/// Roughly how many bytes `data` holds: its strings and keys, and eight for
/// each other value.
pub(super) fn size(data: &Data) -> usize {
    match data {
        Data::String(text) => text.len(),
        Data::List(items) => items.iter().map(size).sum::<usize>() + 8,
        Data::Map(map) => {
            map.iter()
                .map(|(key, value)| key.len() + size(value))
                .sum::<usize>()
                + 8
        },
        // A shared list is the host's, never a component's.
        Data::VirtualList(_) => usize::MAX,
        Data::Nil | Data::Bool(_) | Data::Integer(_) | Data::Number(_) => 8,
    }
}

/// What in `node` sends its mod a message the person did not ask for by
/// using one of its controls: as it lays out or scrolls, as the pointer
/// passes over it or the wheel turns, as a field gains or loses focus or
/// its caret moves, or as a click or a key lands anywhere else. Such a
/// message would pass for a control the person used (`person`), so a
/// component draws none of them.
fn on_its_own(node: &Node) -> Option<&'static str> {
    match node {
        Node::Stack(stack) => {
            let pointer = stack.pointer.as_deref();
            [
                (stack.measure.is_some(), "measure"),
                (stack.outside.is_some(), "outside"),
                (
                    stack.fly.as_ref().is_some_and(|fly| fly.landed.is_some()),
                    "landed",
                ),
                (stack.ends.is_some(), "at_end, scroll_end or reach_end"),
                (!stack.keys.0.is_empty(), "keys"),
                (pointer.is_some_and(|p| p.wheel.is_some()), "wheel"),
                (pointer.is_some_and(|p| p.hover), "hover"),
                (pointer.is_some_and(|p| p.drop.is_some()), "drop"),
                (
                    pointer.is_some_and(|p| {
                        p.carry.is_some() || p.carry_end.is_some() || p.accept.is_some()
                    }),
                    "carry or accept",
                ),
                (
                    pointer.is_some_and(|p| !p.gestures.is_empty()),
                    "rotate, smart_zoom, swipe, force or hold",
                ),
            ]
            .into_iter()
            .find_map(|(uses, what)| uses.then_some(what))
        },
        Node::Split(split) => {
            if split.resize.is_some() {
                Some("resize")
            } else {
                split
                    .panes
                    .iter()
                    .any(|pane| pane.reach_end.is_some())
                    .then_some("reach_end")
            }
        },
        // Each draws over the window past the block (a popover in a layer
        // above every clip), where a click meant for the page would land on
        // it; and their keys and dismiss hear the person anywhere.
        Node::Overlay(_) => Some("ui.overlay"),
        Node::Popover(_) => Some("ui.popover"),
        Node::Input(input) => [
            (input.focus, "focus"),
            (input.blur.is_some(), "blur"),
            (input.select.is_some(), "select"),
            (input.scrolled.is_some(), "scrolled"),
        ]
        .into_iter()
        .find_map(|(uses, what)| uses.then_some(what)),
        // Its outline and section as it lays out and scrolls, what a find
        // found, how far it scrolled.
        Node::Markdown(markdown) => [
            (markdown.outline.is_some(), "outline"),
            (markdown.section.is_some(), "section"),
            (markdown.found.is_some(), "found"),
            (markdown.scrolled.is_some(), "scrolled"),
        ]
        .into_iter()
        .find_map(|(uses, what)| uses.then_some(what)),
        // Each listed so a new element is weighed here: these send only
        // on a click (button, item, link, a revision picked), or nothing,
        // or are refused by `walk` already.
        Node::Panel(_)
        | Node::Text(_)
        | Node::Button(_)
        | Node::Item(_)
        | Node::Badge(_)
        | Node::Icon(_)
        | Node::Image(_)
        | Node::Line(_)
        | Node::Paths(_)
        | Node::Cells(_)
        | Node::RevisionTimeline(_)
        | Node::Hatch(_)
        | Node::Progress(_)
        | Node::Map(_)
        | Node::Terminal(_)
        | Node::Browser(_)
        | Node::Document(_)
        | Node::Video(_)
        | Node::Machine(_)
        | Node::View(_)
        | Node::Luau(_)
        | Node::Divider
        | Node::Spacer
        | Node::Region(_)
        | Node::Mount(_)
        | Node::Instance(_)
        | Node::List(_)
        | Node::Problem(_) => None,
    }
}
