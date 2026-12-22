//! Resolve the semantic control again after every redraw. Never follow a
//! mount, resolve a path supplied by a caller or fall back to an ancestor.

use crate::{Action, CaptureError, Data, MAX_VIEW_NODES, Node, SemanticAction};

struct Search<'a> {
    left: usize,
    found: Option<&'a Node>,
}

impl<'a> Search<'a> {
    fn visit(&mut self, nodes: &'a [Node], target: &SemanticAction) -> Result<(), CaptureError> {
        for node in nodes {
            self.left = self.left.checked_sub(1).ok_or(CaptureError::Limit)?;
            if node.semantic_action() == Some(target) && self.found.replace(node).is_some() {
                return Err(CaptureError::Unsupported);
            }
            match node {
                Node::Stack(stack) => self.visit(&stack.children, target)?,
                Node::Panel(panel) => {
                    self.visit(&panel.actions, target)?;
                    self.visit(&panel.children, target)?;
                },
                Node::Split(split) => {
                    for pane in split.panes.iter().filter(|pane| pane.visible) {
                        self.visit(&pane.children, target)?;
                    }
                },
                Node::Popover(popover) => {
                    self.visit(&popover.anchor, target)?;
                    if popover.open {
                        self.visit(std::slice::from_ref(&popover.content), target)?;
                    }
                },
                Node::Overlay(overlay) if overlay.open => {
                    self.visit(std::slice::from_ref(&overlay.content), target)?;
                },
                Node::List(list) => self.visit(&list.rows, target)?,
                Node::Image(image) => self.visit(&image.overlay, target)?,
                _ => {},
            }
        }
        Ok(())
    }
}

pub(super) fn message<'a>(
    view: &'a Node,
    target: &SemanticAction,
) -> Result<&'a Data, CaptureError> {
    let mut search = Search {
        left: MAX_VIEW_NODES,
        found: None,
    };
    search.visit(std::slice::from_ref(view), target)?;
    let node = search.found.ok_or(CaptureError::Missing)?;
    let (action, extras) = match node {
        Node::Button(button) if !button.disabled => (&button.action, &button.extras),
        Node::Item(item) => (&item.action, &item.extras),
        Node::Stack(stack)
            if !stack
                .extras
                .declaration
                .as_ref()
                .is_some_and(|rule| !rule.enabled) =>
        {
            (&stack.action, &stack.extras)
        },
        _ => return Err(CaptureError::Unsupported),
    };
    if extras.copy.is_some() || extras.held {
        return Err(CaptureError::Unsupported);
    }
    let Some(Action::Send { to: None, msg }) = action else {
        return Err(CaptureError::Unsupported);
    };
    // Workspace rejects forged host publications and desktop replies.
    // Replay has no host envelope or authority to synthesize either.
    if msg.get("desktop").is_some()
        || msg
            .get("topic")
            .and_then(Data::as_str)
            .is_some_and(|name| name.starts_with("provider/") || name.starts_with("app/"))
    {
        return Err(CaptureError::Unsupported);
    }
    Ok(msg)
}
