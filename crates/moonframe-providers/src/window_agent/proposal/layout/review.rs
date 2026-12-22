//! Only the trusted host advances this half of the protocol.
use {
    crate::window_agent::{
        State,
        proposal::{
            ApprovedPatch,
            layout::{LayoutGrant, LayoutSession, Stage, capture, checked_path},
            module::{CheckedComponent, ComponentJob, LocalPreview, LocalReview},
        },
    },
    moonframe_core::{Action, CaptureError, Node, WidthDecision, Workspace},
    std::mem,
};

#[derive(Clone)]
pub(super) struct Target {
    row: Vec<usize>,
    feature: String,
    from: u32,
    to: u32,
    decision: WidthDecision,
    action: Option<Action>,
}

fn row<'a>(mut node: &'a Node, path: &[usize]) -> Result<&'a moonframe_core::Stack, CaptureError> {
    for index in path {
        let Node::Stack(stack) = node else {
            return Err(CaptureError::Stale);
        };
        node = stack.children.get(*index).ok_or(CaptureError::Stale)?;
    }
    match node {
        Node::Stack(stack) if node.semantic_action().is_none() => Ok(stack),
        _ => Err(CaptureError::Denied),
    }
}

impl Target {
    fn verify(&self, root: &Node) -> Result<(), CaptureError> {
        let live = row(root, &self.row)?;
        let next = live.extras.layout.as_ref().ok_or(CaptureError::Denied)?;
        let (before, after, _) = self
            .decision
            .threshold_transition(next, &self.feature, self.from, self.to)
            .ok_or(CaptureError::Denied)?;
        if before == after || live.action != self.action {
            return Err(CaptureError::Denied);
        }
        Ok(())
    }
}

pub struct LayoutJob {
    job: ComponentJob,
    target: Target,
}

impl LayoutJob {
    /// The picked draw is first. The host can further restrict every pair.
    pub fn run_inert(
        self,
        mut check: impl FnMut(usize, Node, &Node) -> Result<(), CaptureError>,
    ) -> Result<CheckedComponent, CaptureError> {
        self.job.run_inert(|index, old, new| {
            if index == 0 {
                self.target.verify(new)?;
            }
            check(index, old, new)
        })
    }
}

impl LayoutSession {
    fn target(&self, ws: &Workspace) -> Result<Target, CaptureError> {
        let s = &self.session;
        let (grant, _) = s.consumers.first().ok_or(CaptureError::Missing)?;
        let root = ws
            .slot(grant.owner)
            .and_then(|slot| slot.view())
            .ok_or(CaptureError::Missing)?;
        let picked = row(root, &s.row)?;
        Ok(Target {
            row: s.row.clone(),
            feature: s.grant.feature.clone(),
            from: s.grant.from,
            to: s.grant.to,
            decision: picked.extras.layout.clone().ok_or(CaptureError::Denied)?,
            action: picked.action.clone(),
        })
    }

    fn advance(&mut self) -> Result<Stage, CaptureError> {
        let stage = mem::replace(&mut self.session.stage, Stage::Closed);
        // A peer that disconnects before approval cancels the request.
        // After approval the host still needs to verify and retain undo.
        if self.endpoint.disconnected()
            && !matches!(stage, Stage::Approved(..) | Stage::Written(..))
        {
            return Err(CaptureError::Denied);
        }
        Ok(stage)
    }

    pub fn prepare(&mut self, ws: &Workspace) -> Result<LayoutJob, CaptureError> {
        let Stage::Queued(report) = self.advance()? else {
            return Err(CaptureError::Denied);
        };
        self.session.current(ws)?;
        let target = self.target(ws)?;
        let s = &mut self.session;
        let draws = capture(ws, &s.consumers)?;
        let g = &s.grant;
        if checked_path(ws, &g.component, &g.before, &draws)? != s.path {
            return Err(CaptureError::Stale);
        }
        let (pending, job) =
            LocalReview::prepare(ws, &g.component, g.before.clone(), g.after.clone(), draws)?;
        s.stage = Stage::Checking(report, pending, target.clone());
        Ok(LayoutJob { job, target })
    }

    pub fn finish(
        &mut self,
        ws: &Workspace,
        checked: CheckedComponent,
    ) -> Result<&mut LocalPreview, CaptureError> {
        let Stage::Checking(report, pending, target) = self.advance()? else {
            return Err(CaptureError::Denied);
        };
        self.session.stage = Stage::Preview(report, pending.finish(ws, checked)?, target);
        match &mut self.session.stage {
            Stage::Preview(_, preview, _) => Ok(preview),
            _ => Err(CaptureError::Denied),
        }
    }

    /// Explicit trusted decision against independently read current bytes.
    pub fn approve(
        &mut self,
        ws: &Workspace,
        current: &str,
    ) -> Result<ApprovedPatch, CaptureError> {
        let Stage::Preview(report, preview, target) = self.advance()? else {
            return Err(CaptureError::Denied);
        };
        let patch = preview.approve(ws, current)?;
        self.session.stage = Stage::Approved(report, target);
        Ok(patch)
    }

    pub(in crate::window_agent) fn conflict(&mut self) {
        if let Stage::Preview(report, ..) = mem::replace(&mut self.session.stage, Stage::Closed) {
            report.conflict();
        }
    }

    pub(in crate::window_agent) fn load_failed(&mut self) {
        if let Stage::Written(report, ..) = mem::replace(&mut self.session.stage, Stage::Closed) {
            report.failed();
        }
    }

    /// Call only after the host's publication worker reports success.
    pub fn written(&mut self) -> Result<(), CaptureError> {
        let Stage::Approved(report, target) = self.advance()? else {
            return Err(CaptureError::Denied);
        };
        self.session.stage = Stage::Written(report.written(), target);
        Ok(())
    }

    /// Verify every loaded consumer and the picked transition before
    /// disclosing a confirmation or issuing the single inverse.
    pub fn loaded(&mut self, ws: &Workspace) -> Result<Option<LayoutGrant>, CaptureError> {
        let Stage::Written(report, target) = self.advance()? else {
            return Err(CaptureError::Denied);
        };
        let s = &mut self.session;
        let verify = || {
            let mut fresh = Vec::new();
            for (grant, old) in &s.consumers {
                let revision = ws.component_revision(grant.owner, *grant)?;
                if &revision == old {
                    return Err(CaptureError::Stale);
                }
                fresh.push((*grant, revision));
            }
            let draws = capture(ws, &fresh)?;
            if checked_path(ws, &s.grant.component, &s.grant.after, &draws)? != s.path {
                return Err(CaptureError::Stale);
            }
            let (saved, permission) = draws.into_iter().next().ok_or(CaptureError::Missing)?;
            let State::Ready(original) = &s.state else {
                return Err(CaptureError::Denied);
            };
            original.check_owner(ws, permission)?;
            target.verify(
                ws.slot(permission.owner)
                    .and_then(|slot| slot.view())
                    .ok_or(CaptureError::Missing)?,
            )?;
            Ok(saved)
        };
        let saved = match verify() {
            Ok(saved) => saved,
            Err(err) => {
                report.failed();
                return Err(err);
            },
        };
        let revision = saved.revision().to_owned();
        report.loaded(revision.clone());
        s.stage = Stage::Loaded(revision);
        let grant = &s.grant;
        Ok(grant.inverse.is_none().then(|| LayoutGrant {
            component: grant.component.clone(),
            feature: grant.feature.clone(),
            from: grant.to,
            to: grant.from,
            before: grant.after.clone(),
            after: grant.before.clone(),
            intent: String::new(),
            request: None,
            inverse: Some((s.path.clone(), std::rc::Rc::new(saved))),
        }))
    }
}
