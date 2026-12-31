//! Host-private projection of a checked candidate. Never share these trees
//! with a client: visible labels can themselves contain sensitive data.
use crate::{CaptureError, Extras, Look, Node, Roots, Rules, Scroll, Text, Workspace};

/// A passive tree with its isolated module's rules, without a VM.
pub struct InertView {
    view: Node,
    rules: Rules,
}

impl InertView {
    pub(super) fn project(
        mut view: Node,
        rules: Rules,
        remaining: &mut usize,
    ) -> Result<Self, CaptureError> {
        let mut todo = vec![&mut view];
        while let Some(node) = todo.pop() {
            *remaining = remaining.checked_sub(1).ok_or(CaptureError::Limit)?;
            match node {
                Node::Stack(stack) => {
                    passive(&mut stack.look, &mut stack.extras);
                    stack.frame.scroll = Scroll::No;
                    stack.frame.follow = false;
                    stack.frame.scrollbar = false;
                    stack.scroll_to = None;
                    stack.measure = None;
                    stack.outside = None;
                    stack.action = None;
                    stack.drag = false;
                    stack.key = None;
                    stack.keys = Default::default();
                    stack.pointer = None;
                    stack.ends = None;
                    todo.extend(&mut stack.children);
                },
                Node::Text(text) => {
                    passive(&mut text.look, &mut text.extras);
                    text.syntax = None;
                    text.reason_display = None;
                },
                Node::Input(input) => {
                    // Even a disabled editor has host identity and focus
                    // machinery. Keep only the visible single-line string.
                    if input.secret
                        || input.browser.is_some()
                        || input.multiline
                        || input.code.is_some()
                    {
                        return Err(CaptureError::Unsupported);
                    }
                    let mut text = Text::plain(
                        input
                            .value
                            .take()
                            .filter(|s| !s.is_empty())
                            .or_else(|| input.placeholder.take())
                            .unwrap_or_default(),
                    );
                    text.truncate = true;
                    *node = Node::Text(text);
                },
                Node::Button(button) => {
                    passive(&mut button.look, &mut button.extras);
                    button.declaration = None;
                    button.action = None;
                    button.disabled = true;
                },
                Node::Badge(badge) => passive(&mut badge.look, &mut badge.extras),
                Node::Progress(progress) => {
                    progress.look.line = None;
                    progress.look.style.transition = None;
                    progress.look.style.delay = None;
                },
                Node::Icon(icon) => {
                    passive(&mut icon.look, &mut icon.extras);
                    icon.spin = false;
                },
                Node::Divider | Node::Spacer => {},
                // No embedded content, resource resolution, lazy children,
                // live mounts or controls with implicit host behavior.
                _ => return Err(CaptureError::Unsupported),
            }
        }
        Ok(Self { view, rules })
    }

    pub fn view(&self) -> &Node {
        &self.view
    }

    /// Transfer into a standalone shell for a private preview window.
    /// Only the theme and stylesheet come from the current workspace.
    /// Never attach providers, inspection clients or file watchers to it.
    pub fn into_workspace(self, live: &Workspace) -> Workspace {
        let mut ws = Workspace::blank(Roots::new([]), live.dark, None, Default::default(), false);
        ws.inert = true;
        ws.stylesheet = live.stylesheet.clone();
        ws.shell.view = Some(self.view);
        ws.shell.rules = self.rules;
        ws.shell.draws = 1;
        ws
    }
}

fn passive(look: &mut Look, extras: &mut Extras) {
    look.line = None;
    look.style.transition = None;
    look.style.delay = None;
    *extras = Extras {
        layout: extras.layout.take(),
        ..Default::default()
    };
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, crate::Progress};

    #[test]
    fn inert_preview_projects_progress_into_inert_workspace() {
        let node = Node::Progress(Progress {
            look: Look::default(),
            value: None,
            busy: true,
            tone: None,
            width: Some(200.0),
            height: Some(6.0),
            grow: false,
        });
        let mut remaining = 16;
        let projected = InertView::project(node, Rules::default(), &mut remaining).unwrap();
        let live = Workspace::blank(Roots::new([]), false, None, Default::default(), false);
        assert!(!live.is_inert());
        let preview = projected.into_workspace(&live);
        assert!(preview.is_inert());
        assert!(matches!(preview.shell().view(), Some(Node::Progress(_))));
    }
}
