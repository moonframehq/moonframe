//! What a component may draw and send: plain elements, up to its element
//! budget, and data of a bounded size.

use {
    super::MAX_NODES,
    crate::{Data, Node},
};

/// Refuses a tree over [`MAX_NODES`] elements, or one holding an element
/// that reaches past the component: a shell, a page, a file or a remote
/// image, another mod, a region, a host view, or a list (whose rows the
/// host asks the mod for), or an input that is a browser's address bar.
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
        | Node::RevisionTimeline(_)
        | Node::Hatch(_)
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
