//! Adapter plugging a private [LayoutSession] (zero conversation-ID disclosure,
//! `action_permission: "none"`, `scope: "picked_layout"`) into [ReviewController].

use {
    crate::window_agent::{
        proposal::{
            layout::{LayoutGrant, LayoutJob, LayoutSession},
            module::CheckedComponent,
        },
        review::{ApprovedReview, ReviewAdapter, ReviewCopy, ReviewError, ReviewSummary},
    },
    moonframe_core::Workspace,
};

/// Passive, host-only preview workspaces for every mounted consumer in capture order.
pub struct LayoutPreviewViews {
    pub views: Vec<(&'static str, Workspace)>,
}

/// Generic host adapter for any component declaring a public `ui.width_decision`
/// reviewed over a private [LayoutSession] without semantic row identifiers.
pub struct LayoutReviewAdapter {
    session: LayoutSession,
    copy: ReviewCopy,
}

impl LayoutReviewAdapter {
    pub fn new(session: LayoutSession, copy: ReviewCopy) -> Self {
        Self { session, copy }
    }

    pub fn drain(&mut self, ws: &Workspace) {
        self.session.drain(ws);
    }

    pub fn session(&self) -> &LayoutSession {
        &self.session
    }

    pub fn session_mut(&mut self) -> &mut LayoutSession {
        &mut self.session
    }
}

impl ReviewAdapter for LayoutReviewAdapter {
    type Checked = CheckedComponent;
    type Inverse = LayoutGrant;
    type Job = LayoutJob;
    type Preview = LayoutPreviewViews;

    fn prepare(&mut self, ws: &Workspace) -> Result<Self::Job, ReviewError> {
        self.session.prepare(ws).map_err(ReviewError::from)
    }

    fn finish(
        &mut self,
        ws: &Workspace,
        checked: Self::Checked,
    ) -> Result<(ReviewSummary, Self::Preview), ReviewError> {
        let feature = self.session.feature().to_owned();
        let (from, to) = self.session.transition();
        let undo = self.session.is_undo();
        let preview = self.session.finish(ws, checked)?;
        let views = preview.take_all_inert_workspaces(ws)?;
        let mut items = Vec::with_capacity(views.len());
        for (_, view) in &views {
            let tree = view.shell().view().ok_or(ReviewError::Missing)?;
            let item = ReviewSummary::item_from_layout(tree, &feature, &self.copy)
                .ok_or(ReviewError::Missing)?;
            items.push(item);
        }
        let summary = ReviewSummary::for_threshold(feature, from, to, undo, &self.copy, items);
        Ok((summary, LayoutPreviewViews { views }))
    }

    fn reject(&mut self) {
        self.session.reject();
    }

    fn approve(
        &mut self,
        ws: &Workspace,
        current_source: &str,
    ) -> Result<ApprovedReview, ReviewError> {
        if current_source != self.session.before() {
            self.session.conflict();
            return Err(ReviewError::Conflict);
        }
        let publish_owner = format!("component:{}", self.session.component());
        let undo = self.session.is_undo();
        let patch = self.session.approve(ws, current_source)?;
        Ok(ApprovedReview::new(patch, publish_owner, undo))
    }

    fn written(&mut self) -> Result<(), ReviewError> {
        self.session.written().map_err(ReviewError::from)
    }

    fn load_failed(&mut self) {
        self.session.load_failed();
    }

    fn loaded(&mut self, ws: &Workspace) -> Result<Option<Self::Inverse>, ReviewError> {
        self.session.loaded(ws).map_err(ReviewError::from)
    }
}
