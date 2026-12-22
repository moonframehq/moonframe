//! Window-thread half of a review session. It holds the captures, the one
//! pending decision and the permission, and never waits or touches disk.
use {
    crate::{
        desktop::review::{Explanation, LayoutEdit, Present, ReviewAccess, ReviewScope},
        window_agent::{
            proposal::module::CheckedComponent,
            review::{
                ApprovedReview, LocalReviewAdapter, LocalReviewJob, ReviewController, ReviewCopy,
                ReviewError, ReviewItem, ReviewSummary,
            },
        },
    },
    moonframe_core::{CaptureGrant, Workspace},
    std::sync::Arc,
};

struct Pending {
    id: Arc<()>,
    controller: ReviewController<LocalReviewAdapter>,
    edit: (u32, u32),
    undo: bool,
}

pub(super) struct WindowReview {
    scope: ReviewScope,
    access: ReviewAccess,
    present: Present,
    pending: Option<Pending>,
}

impl WindowReview {
    pub(super) fn new(scope: ReviewScope, access: ReviewAccess, present: Present) -> Self {
        Self {
            scope,
            access,
            present,
            pending: None,
        }
    }

    fn grant(&self, owner: &str) -> Result<CaptureGrant<'static>, ReviewError> {
        self.scope
            .grants
            .iter()
            .find(|grant| grant.owner == owner)
            .copied()
            .ok_or(ReviewError::Denied)
    }

    pub(super) fn explain(&self, ws: &Workspace, owner: &str) -> Result<Explanation, ReviewError> {
        let grant = self.grant(owner)?;
        let revision = ws.component_revision(owner, grant)?;
        let summary = ws.capture_component(owner, &revision, grant)?.summary();
        Ok(Explanation {
            owner: owner.to_owned(),
            revision,
            summary,
        })
    }

    pub(super) fn explain_first(&self, ws: &Workspace) -> Result<Explanation, ReviewError> {
        let owner = self.scope.grants.first().ok_or(ReviewError::Denied)?.owner;
        self.explain(ws, owner)
    }

    pub(super) fn offer(
        &mut self,
        ws: &Workspace,
        explained: &Explanation,
        edit: LayoutEdit,
        undo: bool,
    ) -> Result<LocalReviewJob, ReviewError> {
        if self.access != ReviewAccess::Edit {
            return Err(ReviewError::Denied);
        }
        let grant = self.grant(&explained.owner)?;
        if ws.component_revision(&explained.owner, grant)? != explained.revision {
            return Err(ReviewError::Stale);
        }
        let mut controller = ReviewController::new(LocalReviewAdapter::new(
            self.scope.component.clone(),
            edit.before,
            edit.after,
            self.scope.grants.clone(),
            "layout",
            edit.from,
            edit.to,
            undo,
            ReviewCopy::new(self.scope.subject.clone(), "Checked views", "", ""),
        ));
        let job = controller.prepare(ws)?;
        // The newest offer is the only one that can be approved.
        self.pending = Some(Pending {
            id: Arc::new(()),
            controller,
            edit: (edit.from, edit.to),
            undo,
        });
        Ok(job)
    }

    pub(super) fn preview(
        &mut self,
        ws: &Workspace,
        checked: CheckedComponent,
    ) -> Result<(Arc<()>, ReviewSummary), ReviewError> {
        let mut pending = self.pending.take().ok_or(ReviewError::Stale)?;
        let (summary, views) = pending.controller.finish(ws, checked)?;
        let mut summary = summary.clone();
        // The shared wording describes a width threshold and names each
        // view's owner. Neither belongs in front of a person here.
        let (from, to) = pending.edit;
        summary.message = format!("{} changes from {from} to {to} pt.", self.scope.subject);
        summary.detail.clone_from(&self.scope.note);
        summary.items = (1..=views.views.len())
            .map(|n| ReviewItem {
                label: format!("View {n}"),
                detail: format!("{to} pt"),
            })
            .collect();
        if !pending.undo {
            (self.present)(&summary, views);
        }
        let id = pending.id.clone();
        self.pending = Some(pending);
        Ok((id, summary))
    }

    /// An outdated ticket leaves the current decision pending.
    fn ticket(&self, id: &Arc<()>) -> Result<(), ReviewError> {
        match &self.pending {
            Some(pending) if Arc::ptr_eq(&pending.id, id) => Ok(()),
            _ => Err(ReviewError::Stale),
        }
    }

    pub(super) fn reject(&mut self, id: &Arc<()>) -> Result<(), ReviewError> {
        self.ticket(id)?;
        self.pending = None;
        Ok(())
    }

    pub(super) fn approve(
        &mut self,
        ws: &Workspace,
        id: &Arc<()>,
        current: &str,
    ) -> Result<ApprovedReview, ReviewError> {
        self.ticket(id)?;
        let mut pending = self.pending.take().ok_or(ReviewError::Stale)?;
        let approved = pending.controller.approve(ws, current)?;
        self.pending = Some(pending);
        Ok(approved)
    }

    pub(super) fn written(&mut self) -> Result<(), ReviewError> {
        self.pending
            .as_mut()
            .ok_or(ReviewError::Stale)?
            .controller
            .written()
    }

    /// The edit was not written, or did not load.
    pub(super) fn close(&mut self) {
        if let Some(mut pending) = self.pending.take() {
            pending.controller.load_failed();
        }
    }

    pub(super) fn verify(&mut self, ws: &Workspace) -> Result<(), ReviewError> {
        let mut pending = self.pending.take().ok_or(ReviewError::Stale)?;
        // The history keeps its own inverse, for redo as well as undo.
        pending.controller.loaded(ws).map(drop)
    }
}
