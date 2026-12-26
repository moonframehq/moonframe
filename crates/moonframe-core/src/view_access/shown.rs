//! What of the app shows, and which of its controls are on.

use {
    super::{Flow, Reading, Visited, is_control},
    crate::{Node, Workspace},
    std::collections::BTreeSet,
};

impl Workspace {
    /// Whether an element is on: selected itself, or, for a control, by a
    /// part of it, as a checkbox's box and a switch's track are.
    pub(super) fn selected(&self, at: Visited<'_>, depth: usize) -> bool {
        match at.node {
            Node::Item(item) if item.selected => return true,
            Node::Stack(stack) if stack.selected => return true,
            Node::Stack(_) if depth > 0 || is_control(at.node) => {},
            _ => return false,
        }
        depth < 3
            && self.children(at, false).into_iter().any(|part| {
                part.owner == at.owner
                    && !is_control(part.node)
                    && matches!(part.node, Node::Stack(_))
                    && self.selected(part, depth + 1)
            })
    }

    /// The mods, copies and components the window shows: what the shell
    /// draws, and what opened in a window of its own.
    pub(crate) fn shown(&self) -> BTreeSet<String> {
        let reading = Reading::new(&|_| true);
        let mut shown = BTreeSet::new();
        for root in std::iter::once(crate::SHELL).chain(self.window_mods()) {
            let Ok(root) = self.view_root(root, &reading) else {
                continue;
            };
            self.walk(
                &reading,
                root,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut |_, at, _| {
                    if !shown.contains(at.owner) {
                        shown.insert(at.owner.to_owned());
                    }
                    Flow::Into
                },
            );
        }
        shown
    }
}
