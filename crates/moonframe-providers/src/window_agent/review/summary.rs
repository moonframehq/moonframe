//! Declarative, host-only review summary and shared Luau confirmation shell.
//! Never includes private identifiers, paths, or source bytes.

use moonframe_core::{Data, Node, Workspace};

/// Host-authored public wording paired with a layout or threshold grant.
/// Keeps app copy declarative instead of switching on app names in Rust.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewCopy {
    pub subject: String,
    pub items_title: String,
    pub shown_label: String,
    pub hidden_label: String,
    pub note: Option<String>,
}

impl ReviewCopy {
    pub fn new(
        subject: impl Into<String>,
        items_title: impl Into<String>,
        shown_label: impl Into<String>,
        hidden_label: impl Into<String>,
    ) -> Self {
        Self {
            subject: subject.into(),
            items_title: items_title.into(),
            shown_label: shown_label.into(),
            hidden_label: hidden_label.into(),
            note: None,
        }
    }

    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn detail_for(&self, shown: bool) -> &str {
        if shown {
            &self.shown_label
        } else {
            &self.hidden_label
        }
    }
}

/// One checked consumer or width sample rendered in the review UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewItem {
    pub label: String,
    pub detail: String,
}

/// Declarative payload consumed by the shared Luau review shell (`confirm.luau`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewSummary {
    pub title: String,
    pub message: String,
    pub items_title: String,
    pub items: Vec<ReviewItem>,
    pub approve_label: String,
    pub cancel_label: String,
    pub detail: Option<String>,
    pub undo: bool,
    pub feature: String,
    pub from: u32,
    pub to: u32,
}

const REVIEW_SHELL: &str = r#"
local confirm = use "confirm"
return mod {
    init = function() return {} end,
    update = function(state, msg)
        if not state.decision and (msg == "confirm" or msg == "cancel") then
            state.decision = msg
            return state
        end
    end,
    view = function(state, app)
        local review = app.review
        return ui.column {
            grow = true,
            review and not state.decision and confirm {
                open = true,
                title = review.title,
                message = review.message,
                detail = review.detail,
                items_title = review.items_title or "Checked views",
                items = review.items,
                cancel_label = review.cancel or "Reject",
                confirm_label = review.approve,
            },
        }
    end,
}
"#;

impl ReviewSummary {
    /// Build a standard declarative summary for any numeric width-threshold edit.
    pub fn for_threshold(
        feature: impl Into<String>,
        from: u32,
        to: u32,
        undo: bool,
        copy: &ReviewCopy,
        items: Vec<ReviewItem>,
    ) -> Self {
        let action = if undo {
            "undo"
        } else {
            "change"
        };
        Self {
            title: format!("Review {action}"),
            message: format!(
                "Minimum width for {} changes from {from} to {to} pt.",
                copy.subject
            ),
            items_title: copy.items_title.clone(),
            items,
            approve_label: format!("Approve {action}"),
            cancel_label: "Reject".into(),
            detail: copy.note.clone(),
            undo,
            feature: feature.into(),
            from,
            to,
        }
    }

    /// Reusable Luau review shell wrapping `app/components/confirm.luau`.
    /// Runs in an isolated VM with no access to live app providers.
    pub fn review_shell_luau() -> &'static str {
        REVIEW_SHELL
    }

    /// Read the explicit decision recorded by [Self::review_shell_luau].
    pub fn decision(ws: &Workspace) -> Option<bool> {
        match ws
            .shell()
            .state_field("decision")
            .as_ref()
            .and_then(Data::as_str)
        {
            Some("confirm") => Some(true),
            Some("cancel") => Some(false),
            _ => None,
        }
    }

    /// Project a checked inert or replayed tree into a width/visibility item
    /// using only the node's declared `public_layout()`.
    pub fn item_from_layout(root: &Node, feature: &str, copy: &ReviewCopy) -> Option<ReviewItem> {
        let (width, shown) = find_layout(root, feature)?;
        Some(ReviewItem {
            label: format!("{width} pt"),
            detail: copy.detail_for(shown).to_owned(),
        })
    }

    /// Convert to the `Data` map published on the review shell's `review` host input.
    pub fn to_data(&self) -> Data {
        let items = self
            .items
            .iter()
            .map(|item| {
                Data::map([
                    ("label", Data::from(item.label.as_str())),
                    ("detail", Data::from(item.detail.as_str())),
                ])
            })
            .collect();
        let mut fields = vec![
            ("title", Data::from(self.title.as_str())),
            ("message", Data::from(self.message.as_str())),
            ("items_title", Data::from(self.items_title.as_str())),
            ("items", Data::List(items)),
            ("approve", Data::from(self.approve_label.as_str())),
            ("cancel", Data::from(self.cancel_label.as_str())),
            ("undo", Data::Bool(self.undo)),
        ];
        if let Some(detail) = &self.detail {
            fields.push(("detail", Data::from(detail.as_str())));
        }
        Data::map(fields)
    }
}

fn find_layout(node: &Node, feature: &str) -> Option<(u32, bool)> {
    if let Some(layout) = node.public_layout()
        && layout.get("feature").and_then(Data::as_str) == Some(feature)
    {
        let width = layout
            .get("width")
            .and_then(Data::as_f64)
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map(|w| w.round() as u32)?;
        let shown = layout.get("shown").and_then(Data::as_bool)?;
        return Some((width, shown));
    }
    match node {
        Node::Stack(s) => s.children.iter().find_map(|c| find_layout(c, feature)),
        Node::Panel(p) => p.children.iter().find_map(|c| find_layout(c, feature)),
        Node::List(l) => l.rows.iter().find_map(|r| find_layout(r, feature)),
        Node::Overlay(o) => find_layout(&o.content, feature),
        _ => None,
    }
}
