//! Adapter plugging a general multi-consumer [LocalReview] (Studio and local
//! component edits) into [ReviewController].

use {
    crate::window_agent::{
        proposal::module::{CheckedComponent, ComponentJob, LocalPreview, LocalReview},
        review::{
            ApprovedReview, ReviewAdapter, ReviewCopy, ReviewError, ReviewItem, ReviewSummary,
        },
    },
    moonframe_core::{CaptureError, CaptureGrant, Node, Workspace},
};

/// Single-use inverse source retained only after verified reload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalInverse {
    pub component: String,
    pub before: String,
    pub after: String,
}

/// Worker replay job for [LocalReviewAdapter].
pub struct LocalReviewJob {
    job: ComponentJob,
}

impl LocalReviewJob {
    pub fn run_inert(
        self,
        check: impl FnMut(usize, Node, &Node) -> Result<(), CaptureError>,
    ) -> Result<CheckedComponent, ReviewError> {
        self.job.run_inert(check).map_err(ReviewError::from)
    }
}

/// Host-only inert preview payload for [LocalReviewAdapter].
pub struct LocalReviewPreview {
    pub views: Vec<(&'static str, Workspace)>,
}

enum State {
    Ready {
        component: String,
        before: String,
        after: String,
        grants: Vec<CaptureGrant<'static>>,
        subtree: Option<String>,
    },
    Checking(LocalReview),
    Preview(LocalPreview),
    Approved(ReloadCheck),
    Written(ReloadCheck),
    Closed,
}

struct ReloadCheck {
    component: String,
    before: String,
    after: String,
    revisions: Vec<(CaptureGrant<'static>, String)>,
}

/// Generic host adapter for local multi-consumer component reviews (such as
/// Studio's `file-line` / `message-line` edits) with inert projection.
pub struct LocalReviewAdapter {
    feature: String,
    from: u32,
    to: u32,
    undo: bool,
    copy: ReviewCopy,
    state: State,
}

impl LocalReviewAdapter {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        component: impl Into<String>,
        before: String,
        after: String,
        grants: Vec<CaptureGrant<'static>>,
        feature: impl Into<String>,
        from: u32,
        to: u32,
        undo: bool,
        copy: ReviewCopy,
    ) -> Self {
        Self {
            feature: feature.into(),
            from,
            to,
            undo,
            copy,
            state: State::Ready {
                component: component.into(),
                before,
                after,
                grants,
                subtree: None,
            },
        }
    }

    #[must_use]
    pub fn with_inert_subtree(mut self, key: impl Into<String>) -> Self {
        if let State::Ready { subtree, .. } = &mut self.state {
            *subtree = Some(key.into());
        }
        self
    }
}

impl ReviewAdapter for LocalReviewAdapter {
    type Checked = CheckedComponent;
    type Inverse = LocalInverse;
    type Job = LocalReviewJob;
    type Preview = LocalReviewPreview;

    fn prepare(&mut self, ws: &Workspace) -> Result<Self::Job, ReviewError> {
        let State::Ready {
            component,
            before,
            after,
            grants,
            subtree,
        } = std::mem::replace(&mut self.state, State::Closed)
        else {
            return Err(ReviewError::Denied);
        };
        let mut draws = Vec::with_capacity(grants.len());
        for grant in grants {
            let revision = ws.component_revision(grant.owner, grant)?;
            let capture = ws.capture_component(grant.owner, &revision, grant)?;
            draws.push((capture, grant));
        }
        let (review, mut job) = LocalReview::prepare(ws, &component, before, after, draws)?;
        if let Some(key) = subtree {
            job = job.inert_subtree(&key);
        }
        self.state = State::Checking(review);
        Ok(LocalReviewJob { job })
    }

    fn finish(
        &mut self,
        ws: &Workspace,
        checked: Self::Checked,
    ) -> Result<(ReviewSummary, Self::Preview), ReviewError> {
        let State::Checking(review) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(ReviewError::Denied);
        };
        let mut preview = review.finish(ws, checked)?;
        let views = preview.take_all_inert_workspaces(ws)?;
        let mut items = Vec::with_capacity(views.len());
        for (owner, view) in &views {
            let item = view
                .shell()
                .view()
                .and_then(|tree| ReviewSummary::item_from_layout(tree, &self.feature, &self.copy))
                .unwrap_or_else(|| ReviewItem {
                    label: (*owner).to_owned(),
                    detail: self.copy.detail_for(!self.undo).to_owned(),
                });
            items.push(item);
        }
        let summary = ReviewSummary::for_threshold(
            self.feature.clone(),
            self.from,
            self.to,
            self.undo,
            &self.copy,
            items,
        );
        self.state = State::Preview(preview);
        Ok((summary, LocalReviewPreview { views }))
    }

    fn reject(&mut self) {
        self.state = State::Closed;
    }

    fn approve(
        &mut self,
        ws: &Workspace,
        current_source: &str,
    ) -> Result<ApprovedReview, ReviewError> {
        let State::Preview(preview) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(ReviewError::Denied);
        };
        if current_source != preview.before() {
            return Err(ReviewError::Conflict);
        }
        let check = ReloadCheck {
            component: preview.name().to_owned(),
            before: preview.before().to_owned(),
            after: preview.after().to_owned(),
            revisions: preview.consumer_revisions(),
        };
        let publish_owner = format!("component:{}", check.component);
        let patch = preview.approve(ws, current_source)?;
        self.state = State::Approved(check);
        Ok(ApprovedReview::new(patch, publish_owner, self.undo))
    }

    fn written(&mut self) -> Result<(), ReviewError> {
        let State::Approved(check) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(ReviewError::Denied);
        };
        self.state = State::Written(check);
        Ok(())
    }

    fn load_failed(&mut self) {
        self.state = State::Closed;
    }

    fn loaded(&mut self, ws: &Workspace) -> Result<Option<Self::Inverse>, ReviewError> {
        let State::Written(check) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(ReviewError::Denied);
        };
        let mut draws = Vec::with_capacity(check.revisions.len());
        for (grant, old_rev) in &check.revisions {
            let new_rev = ws.component_revision(grant.owner, *grant)?;
            if &new_rev == old_rev {
                return Err(ReviewError::Stale);
            }
            draws.push((ws.capture_component(grant.owner, &new_rev, *grant)?, *grant));
        }
        let evidence: Vec<_> = draws.iter().map(|(d, g)| (d, *g)).collect();
        ws.checked_component_path(&check.component, &check.after, &evidence)?;
        Ok((!self.undo).then_some(LocalInverse {
            component: check.component,
            before: check.after,
            after: check.before,
        }))
    }
}
