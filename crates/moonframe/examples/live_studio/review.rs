//! Drives Studio previews and approvals through the shared framework
//! [ReviewBridge] and [ReviewController<LocalReviewAdapter>].
//! The window thread never waits on worker replay or disk I/O.
use {
    crate::edit::Spec,
    moonframe_core::{
        CaptureError, CaptureGrant, Data, FontSize, Node, Paint, SHELL, SemanticAction, Workspace,
    },
    moonframe_providers::window_agent::{
        WindowAgent,
        review::{
            LocalReviewAdapter, ReviewBridge, ReviewController, ReviewCopy, ReviewError,
            ReviewSummary,
        },
    },
    serde_json::{Value, json},
    std::{fs, path::PathBuf},
};

const GRANT: CaptureGrant<'static> = CaptureGrant {
    owner: SHELL,
    inputs: &["studio"],
};

type WindowState = Option<ReviewController<LocalReviewAdapter>>;

pub struct Reviewer {
    root: PathBuf,
    bridge: ReviewBridge<WindowState>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pick {
    pub component: &'static str,
    pub app: &'static str,
    pub id: String,
    pub width: u32,
}

impl Pick {
    fn check(&self, ws: &Workspace, spec: Spec, approving: bool) -> Result<Option<i64>, String> {
        let state = ws
            .shell()
            .state()
            .and_then(Result::ok)
            .ok_or("No inspected row")?;
        if state.get("app").and_then(|v| v.as_str()) != Some(self.app)
            || state.get("id").and_then(|v| v.as_str()) != Some(&self.id)
            || state.get("width").and_then(|v| v.as_i64()) != Some(self.width.into())
        {
            return Err("Target or width changed. Inspect again.".into());
        }
        // Returning to the same row cannot revive a discarded ticket.
        // Only an active, unexpired approval from this shell may write.
        if approving
            && !state.get("pending").is_some_and(|pending| {
                pending.get("op").and_then(Data::as_str) == Some("approve")
                    && pending.get("stale").is_none()
            })
        {
            return Err("Review expired. Preview again.".into());
        }
        let row = ws
            .explain_row(SHELL, &self.target(), false)
            .map_err(|_| "The inspected row is no longer visible. Inspect again.")?;
        let decision = row.get("declared").and_then(|v| v.get("layout"));
        let spec_json = spec.json();
        let feature = match spec_json["layout"].as_str() {
            Some("hide") => "detail",
            Some("adaptive") => "inline_detail",
            _ if decision.is_none() => return Ok(None),
            _ => return Err("The displayed rule changed. Pick again.".into()),
        };
        let actual = decision.ok_or("The row has no current public width decision.")?;
        let minimum = actual.get("minimum").and_then(Data::as_i64);
        if actual.get("feature").and_then(Data::as_str) != Some(feature)
            || actual.get("width").and_then(Data::as_i64) != Some(self.width.into())
            || minimum != spec_json["minimum"].as_i64()
            || actual.get("shown").and_then(Data::as_bool)
                != minimum.map(|n| i64::from(self.width) >= n)
        {
            return Err("The displayed width rule changed. Pick again.".into());
        }
        Ok(actual.get("line").and_then(Data::as_i64))
    }

    fn target(&self) -> SemanticAction {
        SemanticAction {
            action: "studio.select".into(),
            id: self.id.clone(),
        }
    }
}

// The demo presents both lists as stacks. Verify that a presentation edit
// preserves each row's identity, selection and actual click in order.
fn rows<'a>(node: &'a Node, out: &mut Vec<(&'a SemanticAction, bool, &'a moonframe_core::Action)>) {
    if let Node::Stack(stack) = node {
        if let Some(target) = node.semantic_action()
            && target.action == "studio.select"
            && let Some(action) = &stack.action
        {
            out.push((target, stack.selected, action));
        }
        for child in &stack.children {
            rows(child, out);
        }
    }
}

// Only the generated label pair can cross into the trusted synthetic
// playground. Never serialize a Node, its handlers, or surrounding inputs.
fn sample(view: &Node) -> Option<Value> {
    let Node::Stack(anchor) = view else {
        return None;
    };
    let [Node::Stack(label)] = anchor.children.as_slice() else {
        return None;
    };
    if !(1..=2).contains(&label.children.len()) {
        return None;
    }
    let mut children = Vec::new();
    for child in &label.children {
        let Node::Text(text) = child else {
            return None;
        };
        let color = text.look.style.color?;
        let Paint::Fixed(shade) = color.paint else {
            return None;
        };
        if shade.light != shade.dark || color.alpha != 1.0 || text.text.len() > 256 {
            return None;
        }
        let size = match text.size {
            Some(FontSize::Step(step)) => Some(step.name()),
            Some(FontSize::Pixels(_)) => return None,
            None => None,
        };
        children.push(json!({
            "text": text.text, "truncate": text.truncate, "size": size,
            "weight": text.weight.map(|w| w.name()), "tone": text.tone.map(|t| t.name()),
            "color": format!("#{:08x}", shade.light),
        }));
    }
    Some(json!({
        "direction": label.direction.name(), "align": label.align.name(),
        "grow": label.frame.grow, "gap": label.look.style.gap, "children": children,
    }))
}

pub fn connect(root: PathBuf) -> (WindowAgent, Reviewer) {
    let (agent, bridge) = ReviewBridge::connect();
    (agent, Reviewer { root, bridge })
}

impl Reviewer {
    pub fn verify(&mut self, pick: Pick, spec: Spec) -> Result<Option<i64>, String> {
        self.bridge.call(move |ws, _| pick.check(ws, spec, false))
    }

    /// Preview publication changes the shell, so approval checks the same
    /// immutable program again on a fresh capture of the current inputs.
    pub fn review(
        &mut self,
        pick: &Pick,
        spec: Spec,
        candidate: Spec,
        reverse: bool,
        copy: &ReviewCopy,
        approval: Option<Value>,
    ) -> Result<(Value, ReviewSummary), String> {
        let before = spec.source();
        let after = candidate.source();
        let source = self
            .root
            .join(format!("components/{}.luau", pick.component));
        let current =
            fs::read_to_string(&source).map_err(|_| "Cannot read the original component")?;
        if current != before {
            return Err("Source changed. This review has expired.".into());
        }
        let target = pick.clone();
        let approving = approval.is_some();
        let copy = copy.clone();
        let job = self.bridge.call(move |ws, pending| {
            target.check(ws, spec, approving)?;
            let adapter = LocalReviewAdapter::new(
                target.component,
                before,
                after,
                vec![GRANT],
                spec.feature(),
                spec.minimum(),
                candidate.minimum(),
                reverse,
                copy,
            )
            .with_inert_subtree("studio-label");
            let mut controller = ReviewController::new(adapter);
            let job = controller
                .prepare(ws)
                .map_err(|e| format!("Cannot stage the component ({e:?})"))?;
            *pending = Some(controller);
            Ok(job)
        })?;
        // Both full programs come from the closed Spec compiler. Unchanged
        // draws are valid, e.g. moving a breakpoint outside the current pane.
        let target = pick.target();
        let checked = job
            .run_inert(|_, old, new| {
                let (mut before, mut after) = (Vec::new(), Vec::new());
                rows(&old, &mut before);
                rows(new, &mut after);
                if before != after || !after.iter().any(|(key, ..)| **key == target) {
                    return Err(CaptureError::Unsupported);
                }
                Ok(())
            })
            .map_err(|e| format!("Preview failed ({e:?})"))?;
        let (sample, summary, approved) = self.bridge.call(move |ws, pending| {
            let mut controller = pending.take().ok_or("Preview expired")?;
            let (summary, preview) = controller
                .finish(ws, checked)
                .map_err(|_| "View changed. Try again.")?;
            let summary = summary.clone();
            let label = preview
                .views
                .first()
                .and_then(|(_, view)| view.shell().view())
                .and_then(sample)
                .ok_or("Unsupported sample")?;
            if let Some(expected) = approval {
                if expected != label {
                    controller.reject();
                    return Err("Sample changed. Preview again.".into());
                }
                let approved = controller.approve(ws, &current).map_err(|err| match err {
                    ReviewError::Conflict => "Source changed. This review has expired.",
                    _ => "Approval expired",
                })?;
                *pending = Some(controller);
                return Ok((label, summary, Some(approved)));
            }
            controller.reject();
            Ok((label, summary, None))
        })?;
        if let Some(approved) = approved {
            let receipt = approved
                .commit(self.root.clone(), || {})
                .map_err(|_| "Could not start the save")?;
            receipt
                .recv()
                .map_err(|_| "Save interrupted")?
                .map_err(|e| format!("Save failed ({e})"))?;
            self.bridge.call(|_, pending| {
                if let Some(mut controller) = pending.take() {
                    let _ = controller.written();
                }
                Ok(())
            })?;
        }
        Ok((sample, summary))
    }
}
