//! An inspector pick as its report says it, for an agent or the mod that
//! asked for it: the element, where it was built, what a click on it sends
//! ([`Sends`]), and the live values its mod drew it from
//! ([`ViewContext::report`]). Each window's backend says what it knows of
//! the pick ([`PickReport`]); the report is written here for all of them.

use {
    crate::{
        Action, ActionPermission, ActionScope, Data, Input, LayoutObservation, Node,
        SemanticAction, ViewContext, Workspace,
    },
    std::{fmt::Write as _, path::Path},
};

/// A message an element sends, at most.
const MESSAGE: usize = 300;
/// What an input's message holds in place of its text and caret.
const TEXT: &str = "<text>";
const CARET: &str = "<caret byte>";

/// What clicking, or typing in, an element sends: kept as it is drawn,
/// and written out only for the pick a report is made of.
#[derive(Clone, Debug, PartialEq)]
pub enum Sends {
    Click(Action),
    /// An input's messages as it is typed in, submitted and left.
    Typing {
        to: Option<String>,
        change: Option<Data>,
        submit: Option<Data>,
        blur: Option<Data>,
    },
}

impl Sends {
    /// What `node` sends, when it sends anything.
    pub fn of(node: &Node) -> Option<Self> {
        let action = match node {
            Node::Stack(stack) => stack.action.as_ref(),
            Node::Button(button) => button.action.as_ref(),
            Node::Item(item) => item.action.as_ref(),
            Node::Input(input) => return typing(input),
            _ => None,
        }?;
        Some(Self::Click(action.clone()))
    }

    /// The mod it goes to, when not the one that drew it.
    pub fn to(&self) -> Option<&str> {
        match self {
            Self::Click(Action::Send { to, .. } | Action::Browser { to, .. })
            | Self::Typing { to, .. } => to.as_deref(),
            Self::Click(Action::Command(_) | Action::Window(_)) => None,
        }
    }

    /// As the report says it.
    pub fn describe(&self) -> String {
        match self {
            Self::Click(action) => click(action),
            Self::Typing {
                to,
                change,
                submit,
                blur,
            } => typed(to.as_deref(), [
                ("change", change.as_ref()),
                ("submit", submit.as_ref()),
                ("blur", blur.as_ref()),
            ])
            .unwrap_or_default(),
        }
    }
}

fn typing(input: &Input) -> Option<Sends> {
    let any = input.change.is_some() || input.submit.is_some() || input.blur.is_some();
    any.then(|| Sends::Typing {
        to: input.to.clone(),
        change: input.change.clone(),
        submit: input.submit.clone(),
        blur: input.blur.clone(),
    })
}

/// What an input sends, in the shape `update` gets: the host adds the
/// text as `value` (wrapping a message that is not a table as `{ msg,
/// value }`), and on change where the caret is.
fn typed(to: Option<&str>, events: [(&str, Option<&Data>); 3]) -> Option<String> {
    let sends: Vec<String> = events
        .into_iter()
        .filter_map(|(on, msg)| {
            let mut sent = Input::message(msg?, TEXT);
            if on == "change"
                && let Data::Map(fields) = &mut sent
            {
                fields.insert("caret".to_owned(), Data::from(CARET));
            }
            Some(format!("on {on} sends {}", send(to, &sent)))
        })
        .collect();
    (!sends.is_empty()).then(|| {
        format!(
            "{} ({TEXT} and {CARET} stand for the field's own)",
            sends.join("; ")
        )
    })
}

fn click(action: &Action) -> String {
    match action {
        Action::Send { to, msg } => format!("a click sends {}", send(to.as_deref(), msg)),
        Action::Command(command) => format!("a click runs the app command {command:?}"),
        Action::Browser { id, command, .. } => {
            format!("a click does {command:?} in the browser {id:?}")
        },
        Action::Window(name) => format!("a click opens the mod {name} in its own window"),
    }
}

fn send(to: Option<&str>, msg: &Data) -> String {
    let to = to.map_or_else(
        || "its mod's update".to_owned(),
        |to| format!("{to}'s update"),
    );
    format!("{} to {to}", msg.to_luau_line(MESSAGE))
}

/// What a backend knows of a pick, for [`Workspace::pick_report`].
#[derive(Default)]
pub struct PickReport<'a> {
    /// The element, as the inspector names it.
    pub element: &'a str,
    /// The innermost mod that drew it.
    pub owner: &'a str,
    /// The file and line that built it.
    pub at: &'a str,
    /// The elements around it, outermost first.
    pub inside: &'a [&'a str],
    /// Where it was drawn: x, y, width and height in pixels.
    pub drawn: Option<[f32; 4]>,
    pub sends: Option<&'a Sends>,
    /// Where to copy the file that built it when that ships signed.
    pub copy_to: Option<&'a Path>,
}

fn width_reason(layout: &Data) -> Option<String> {
    let feature = layout.get("feature")?.as_str()?.replace('_', " ");
    let minimum = layout.get("minimum")?.as_f64()?;
    let decision = if layout.get("shown")?.as_bool()? {
        "show"
    } else {
        "hide"
    };
    let input = layout.get("input")?.as_str()?;
    let mut reason = match input {
        "band" => format!("The parent chose to {decision} {feature}. The exact width is unknown."),
        "unknown" => format!("Waiting for a width to decide whether to show {feature}."),
        "prop" | "measured" => {
            let source = if input == "prop" {
                "supplied"
            } else {
                "measured"
            };
            let width = layout.get("width")?.as_f64()?;
            let comparison = layout.get("comparison")?.as_str()?;
            format!(
                "The layout rule chose to {decision} {feature} because the {source} width is {width} {comparison} {minimum} pt."
            )
        },
        _ => return None,
    };
    if let Some(line) = layout.get("minimum_line").and_then(Data::as_i64) {
        let _ = write!(reason, " Minimum declared on line {line}.");
    }
    Some(reason)
}

impl Workspace {
    /// While recording inspector hits, retain the exact draw revision of a
    /// semantic control even without a connected agent. Never resolve it
    /// by matching text against a later frame.
    pub fn inspector_action(&self, owner: &str, node: &Node) -> Option<(String, SemanticAction)> {
        let action = node.semantic_action()?;
        let revision = self.slot(owner)?.action_revision(owner);
        Some((revision, action.clone()))
    }

    /// Extend an inspector report with the public rule and on-demand causal
    /// provenance (winning style, draw revision and cause ancestry) that the
    /// picked control evaluated. Never infer visibility, clipping or presentation.
    pub fn pick_report_with_action(
        &self,
        pick: &PickReport,
        asker: Option<&str>,
        action: Option<&(String, SemanticAction)>,
    ) -> String {
        self.pick_report_causal(pick, asker, action, None)
    }

    /// Extend an inspector report with revision-bound causal provenance:
    /// actual renderer-observed layout allocation & clipping (`layout`),
    /// winning style rules, draw cause ancestry, and explicit unknowns.
    pub fn pick_report_causal(
        &self,
        pick: &PickReport,
        asker: Option<&str>,
        action: Option<&(String, SemanticAction)>,
        layout: Option<&LayoutObservation>,
    ) -> String {
        let mut out = self.pick_report(pick, asker);
        let may_read = self.may_read_context(pick.owner, asker);
        let include_private = asker.is_none();
        if let Some((revision, target)) = action {
            if may_read
                && let Ok(explanation) = self.explain_causal(
                    pick.owner,
                    ActionScope {
                        permission: ActionPermission::Read,
                        namespace: None,
                    },
                    target,
                    revision,
                    None,
                    include_private,
                    layout,
                )
            {
                if let Some(rule) = explanation
                    .base
                    .get("declared")
                    .and_then(|d| d.get("layout"))
                    && let Some(reason) = width_reason(rule)
                {
                    let _ = writeln!(out, "- {reason}");
                }
                for line in explanation.summary_lines() {
                    let _ = writeln!(out, "- {line}");
                }
            }
        } else if may_read && let Some(obs) = layout {
            let _ = writeln!(out, "- {}", obs.summary(include_private));
            let _ = writeln!(out, "- unknown: presentation");
        }
        out
    }

    /// The report on `pick` for `asker`, the mod it is handed to, or the
    /// user's own (none). What the element sends and its mod's values are
    /// read only as [`Workspace::may_read_context`] allows.
    pub fn pick_report(&self, pick: &PickReport, asker: Option<&str>) -> String {
        let mut out = String::from("Selected in Moonframe (Developer > Inspect Element):\n");
        let _ = writeln!(out, "- element: {}", pick.element);
        let _ = writeln!(out, "- mod: {}, drawn by {}", pick.owner, pick.at);
        if !pick.inside.is_empty() {
            let _ = writeln!(out, "- inside: {}", pick.inside.join(" > "));
        }
        if let Some([x, y, width, height]) = pick.drawn {
            let _ = writeln!(out, "- drawn at {x:.0},{y:.0}, {width:.0}×{height:.0} px");
        }
        // What it sends can carry the state of the mod that drew it, or of
        // the one it goes to, so it is read as both are.
        if let Some(sends) = pick.sends
            && self.may_read_context(pick.owner, asker)
            && sends.to().is_none_or(|to| self.may_read_context(to, asker))
        {
            let _ = writeln!(out, "- {}", sends.describe());
        }
        if let Some(copy) = pick.copy_to {
            let _ = writeln!(
                out,
                "- read-only: that file ships in the signed app. Copy it to {} and change the \
                 copy, which replaces it at once",
                copy.display()
            );
        }
        if let Some(context) = self.view_context_for(pick.owner, asker) {
            out.push_str(&ViewContext::report(&context, pick.owner));
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "pick_report/tests.rs"]
mod tests;
