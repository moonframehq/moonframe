//! Host-only review for a complete local module. No transport request
//! creates one or supplies the program. A source edit affects all mounts.
use {
    crate::window_agent::proposal::ApprovedPatch,
    moonframe_core::{
        CaptureError, CaptureGrant, ComponentCapture, ComponentReplay, InertView, MAX_SOURCE, Node,
        Workspace,
    },
    std::sync::Arc,
};

/// A proposed change tied to one captured owner and the exact program
/// the host reviewed. Dropping it declines the edit. The host must check
/// the candidate in isolation and authorize the entire module separately.
pub struct ModuleReview<'a> {
    draw: &'a ComponentCapture,
    module: &'a str,
    before: &'a str,
    after: &'a str,
}

impl<'a> ModuleReview<'a> {
    pub fn new(
        draw: &'a ComponentCapture,
        module: &'a str,
        before: &'a str,
        after: &'a str,
    ) -> Result<Self, CaptureError> {
        validate(module, before, after)?;
        Ok(Self {
            draw,
            module,
            before,
            after,
        })
    }

    /// Consume a trusted host decision. Check the draw, loaded source and
    /// fresh disk baseline again. The worker also checks the destination
    /// and displaced bytes before publishing into a disposable project.
    pub fn approve(
        self,
        ws: &Workspace,
        grant: CaptureGrant<'_>,
        current_source: &str,
    ) -> Result<ApprovedPatch, CaptureError> {
        let path = self
            .draw
            .checked_module_path(ws, grant, self.module, self.before)?;
        if current_source != self.before {
            return Err(CaptureError::Stale);
        }
        Ok(ApprovedPatch {
            owner: self.module.to_owned(),
            source: Some(path.to_owned()),
            before: self.before.to_owned(),
            after: self.after.to_owned(),
        })
    }
}

fn validate(module: &str, before: &str, after: &str) -> Result<(), CaptureError> {
    if !moonframe_core::entries::module_name(module) || module.contains(':') {
        return Err(CaptureError::Denied);
    }
    if before.len().max(after.len()) > MAX_SOURCE {
        return Err(CaptureError::Limit);
    }
    if before == after || after.is_empty() {
        return Err(CaptureError::Unsupported);
    }
    Ok(())
}

/// Host decision covering a shared library file and every loaded consumer.
/// The host separately checks the candidate and authorizes the whole file,
/// including its future uses. This is never a transport operation.
pub struct ComponentReview<'a> {
    name: &'a str,
    before: &'a str,
    after: &'a str,
}

impl<'a> ComponentReview<'a> {
    pub fn new(name: &'a str, before: &'a str, after: &'a str) -> Result<Self, CaptureError> {
        validate(name, before, after)?;
        Ok(Self {
            name,
            before,
            after,
        })
    }

    /// Bind every candidate tree to its exact capture. No re-capture or
    /// substitution of a newer peer is possible at approval. The host must
    /// authorize all source before this synchronous isolated evaluation.
    pub fn preview<'d>(
        self,
        ws: &Workspace,
        draws: &[(&'d ComponentCapture, CaptureGrant<'d>)],
    ) -> Result<ComponentPreview<'a, 'd>, CaptureError> {
        let (pending, job) = self.prepare(ws, draws)?;
        pending.finish(job.run()?)
    }

    /// Snapshot the authorized inputs on the host. Keep the pending decision
    /// with the original draws and send only the owned replay job to a worker.
    /// As for preview, the host must independently trust the entire candidate.
    pub fn prepare<'d>(
        self,
        ws: &Workspace,
        draws: &[(&'d ComponentCapture, CaptureGrant<'d>)],
    ) -> Result<(PendingComponent<'a, 'd>, ComponentJob), CaptureError> {
        let replay = ws.prepare_component_change(self.name, self.before, self.after, draws)?;
        let ticket = Arc::new(());
        Ok((
            PendingComponent {
                ticket: ticket.clone(),
                review: self,
                draws: draws.to_vec(),
            },
            ComponentJob {
                ticket,
                replay,
                retain_views: true,
            },
        ))
    }

    /// For previously supported mod-only reviews with independent previews.
    /// Mounted components always require a bound preview of their own state.
    pub fn approve(
        self,
        ws: &Workspace,
        draws: &[(&ComponentCapture, CaptureGrant<'_>)],
        current_source: &str,
    ) -> Result<ApprovedPatch, CaptureError> {
        if draws.iter().any(|(draw, _)| draw.is_component_instance()) {
            return Err(CaptureError::Unsupported);
        }
        self.finish(ws, draws, current_source)
    }

    /// Check the exact set of fresh host-granted draws at decision time.
    /// The worker independently checks the destination and original bytes.
    fn finish(
        self,
        ws: &Workspace,
        draws: &[(&ComponentCapture, CaptureGrant<'_>)],
        current_source: &str,
    ) -> Result<ApprovedPatch, CaptureError> {
        if current_source != self.before {
            return Err(CaptureError::Stale);
        }
        let path = ws.checked_component_path(self.name, self.before, draws)?;
        Ok(ApprovedPatch {
            owner: format!("component:{}", self.name),
            source: Some(path.to_owned()),
            before: self.before.to_owned(),
            after: self.after.to_owned(),
        })
    }
}

/// Single-use host half of a review. Dropping it cancels approval.
pub struct PendingComponent<'a, 'd> {
    ticket: Arc<()>,
    review: ComponentReview<'a>,
    draws: Vec<(&'d ComponentCapture, CaptureGrant<'d>)>,
}

/// Owned replay with no references to the live workspace or its VMs.
pub struct ComponentJob {
    ticket: Arc<()>,
    replay: ComponentReplay,
    retain_views: bool,
}

/// Opaque worker result. Only its matching host half can access the views.
pub struct CheckedComponent {
    ticket: Arc<()>,
    views: Vec<Node>,
    inert: Vec<Option<InertView>>,
}

impl ComponentJob {
    pub fn run(self) -> Result<CheckedComponent, CaptureError> {
        self.run_checked(|_, _, _| Ok(()))
    }

    /// Validate each consumer on the worker in the original capture order.
    /// The predicate may reject a change but cannot replace a candidate tree.
    pub fn run_checked(
        self,
        mut check: impl FnMut(usize, Node, &Node) -> Result<(), CaptureError>,
    ) -> Result<CheckedComponent, CaptureError> {
        let pairs = self.replay.run()?;
        let mut views = Vec::new();
        for (index, (old, new)) in pairs.into_iter().enumerate() {
            check(index, old, &new)?;
            if self.retain_views {
                views.push(new);
            }
        }
        Ok(CheckedComponent {
            ticket: self.ticket,
            views,
            inert: Vec::new(),
        })
    }

    /// Restrict run_inert output to one keyed stack at the same unique
    /// position in every original/candidate pair. No change to validation.
    pub fn inert_subtree(mut self, key: &str) -> Self {
        self.replay = self.replay.inert_subtree(key);
        self
    }

    /// Worker path for LocalReview. The predicate sees the real old and new
    /// trees before projection. Only passive results can reach LocalPreview.
    /// An unsupported consumer rejects the entire job.
    pub fn run_inert(
        self,
        check: impl FnMut(usize, Node, &Node) -> Result<(), CaptureError>,
    ) -> Result<CheckedComponent, CaptureError> {
        if self.retain_views {
            return Err(CaptureError::Unsupported);
        }
        let inert = self
            .replay
            .run_inert(check)?
            .into_iter()
            .map(Some)
            .collect();
        Ok(CheckedComponent {
            ticket: self.ticket,
            views: Vec::new(),
            inert,
        })
    }
}

impl<'a, 'd> PendingComponent<'a, 'd> {
    /// Replayed views grant no write permission. Approval still validates
    /// all original consumers against live state and the disk baseline.
    pub fn finish(
        self,
        checked: CheckedComponent,
    ) -> Result<ComponentPreview<'a, 'd>, CaptureError> {
        if !Arc::ptr_eq(&self.ticket, &checked.ticket) {
            return Err(CaptureError::Stale);
        }
        Ok(ComponentPreview {
            review: self.review,
            draws: self.draws,
            views: checked.views,
        })
    }
}

/// One trusted review decision. Keep the trees private. Dropping cancels it.
pub struct ComponentPreview<'a, 'd> {
    review: ComponentReview<'a>,
    draws: Vec<(&'d ComponentCapture, CaptureGrant<'d>)>,
    views: Vec<Node>,
}

impl ComponentPreview<'_, '_> {
    pub fn view(&self, owner: &str) -> Option<&Node> {
        self.draws
            .iter()
            .zip(&self.views)
            .find_map(|((draw, _), view)| (draw.owner() == owner).then_some(view))
    }

    /// The host must still authorize the whole file and all grants. Recheck
    /// the original membership, every draw and the fresh disk baseline.
    pub fn approve(
        self,
        ws: &Workspace,
        current_source: &str,
    ) -> Result<ApprovedPatch, CaptureError> {
        self.review.finish(ws, &self.draws, current_source)
    }
}

/// Host-owned review that can survive multiple event-loop turns. The captures
/// and Lua-adjacent data stay local while the worker owns the replay job.
pub struct LocalReview {
    name: String,
    before: String,
    after: String,
    draws: Vec<(ComponentCapture, CaptureGrant<'static>)>,
    ticket: Arc<()>,
}

pub struct LocalPreview {
    review: LocalReview,
    inert: Vec<Option<InertView>>,
}

impl LocalReview {
    /// Authorize the entire candidate and all consumers before calling this.
    pub fn prepare(
        ws: &Workspace,
        name: &str,
        before: String,
        after: String,
        draws: Vec<(ComponentCapture, CaptureGrant<'static>)>,
    ) -> Result<(Self, ComponentJob), CaptureError> {
        let evidence: Vec<_> = draws.iter().map(|(draw, grant)| (draw, *grant)).collect();
        let (pending, mut job) =
            ComponentReview::new(name, &before, &after)?.prepare(ws, &evidence)?;
        // A local job may retain only a worker-projected inert tree.
        job.retain_views = false;
        let ticket = pending.ticket;
        Ok((
            Self {
                name: name.to_owned(),
                before,
                after,
                draws,
                ticket,
            },
            job,
        ))
    }

    /// Accept only the exact worker's result and revalidate the live session
    /// before displaying the decision. Worker predicates verify the views.
    pub fn finish(
        self,
        ws: &Workspace,
        checked: CheckedComponent,
    ) -> Result<LocalPreview, CaptureError> {
        if !Arc::ptr_eq(&self.ticket, &checked.ticket) {
            return Err(CaptureError::Stale);
        }
        self.recheck(ws)?;
        Ok(LocalPreview {
            review: self,
            inert: checked.inert,
        })
    }

    fn recheck(&self, ws: &Workspace) -> Result<(), CaptureError> {
        let evidence: Vec<_> = self
            .draws
            .iter()
            .map(|(draw, grant)| (draw, *grant))
            .collect();
        ws.checked_component_path(&self.name, &self.before, &evidence)?;
        Ok(())
    }
}

impl LocalPreview {
    /// Host-only, in capture order. Still contains private display text.
    /// Absent for ordinary jobs and after transferring the view to a window.
    pub fn inert_view(&self, index: usize) -> Option<&Node> {
        self.inert.get(index)?.as_ref().map(InertView::view)
    }

    pub(in crate::window_agent) fn name(&self) -> &str {
        &self.review.name
    }

    pub(in crate::window_agent) fn before(&self) -> &str {
        &self.review.before
    }

    pub(in crate::window_agent) fn after(&self) -> &str {
        &self.review.after
    }

    pub(in crate::window_agent) fn consumer_revisions(
        &self,
    ) -> Vec<(CaptureGrant<'static>, String)> {
        self.review
            .draws
            .iter()
            .map(|(draw, grant)| (*grant, draw.revision().to_owned()))
            .collect()
    }

    /// Move one view into a separate static shell after rechecking every
    /// consumer. The host retains the approval ticket for the live workspace.
    pub fn take_inert_workspace(
        &mut self,
        ws: &Workspace,
        index: usize,
    ) -> Result<Workspace, CaptureError> {
        self.review.recheck(ws)?;
        let view = self
            .inert
            .get_mut(index)
            .and_then(Option::take)
            .ok_or(CaptureError::Missing)?;
        Ok(view.into_workspace(ws))
    }

    /// Transfer the complete set to the trusted review UI in capture order.
    /// Check freshness once for the group and refuse a partial or repeated
    /// transfer. Both the owner names and the display trees stay host-only.
    pub fn take_all_inert_workspaces(
        &mut self,
        ws: &Workspace,
    ) -> Result<Vec<(&'static str, Workspace)>, CaptureError> {
        self.review.recheck(ws)?;
        if self.inert.len() != self.review.draws.len() || self.inert.iter().any(Option::is_none) {
            return Err(CaptureError::Missing);
        }
        self.inert
            .iter_mut()
            .zip(&self.review.draws)
            .map(|(view, (_, grant))| {
                let view = view.take().ok_or(CaptureError::Missing)?;
                Ok((grant.owner, view.into_workspace(ws)))
            })
            .collect()
    }

    /// Revalidate again at the explicit decision, including the disk input.
    pub fn approve(self, ws: &Workspace, current: &str) -> Result<ApprovedPatch, CaptureError> {
        let review = self.review;
        let evidence: Vec<_> = review
            .draws
            .iter()
            .map(|(draw, grant)| (draw, *grant))
            .collect();
        ComponentReview::new(&review.name, &review.before, &review.after)?
            .finish(ws, &evidence, current)
    }
}

#[cfg(test)]
mod tests;
