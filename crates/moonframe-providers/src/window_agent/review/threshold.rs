//! Adapter plugging [ThresholdMode] (Explorer and any other declared numeric
//! width threshold on a module) into [ReviewController].

use {
    crate::window_agent::{
        proposal::threshold::{
            CheckedThreshold, PendingThreshold, ThresholdEdit, ThresholdJob, ThresholdMeta,
            ThresholdMode, ThresholdPreview, ThresholdUndo,
        },
        review::{
            ApprovedReview, ReviewAdapter, ReviewCopy, ReviewError, ReviewItem, ReviewSummary,
        },
    },
    moonframe_core::{CaptureGrant, Node, Workspace},
};

/// One neighboring width sample verified on the worker thread.
pub struct WidthComparison {
    pub width: u32,
    pub before: Node,
    pub after: Node,
}

/// Worker job combining optional width sampling with the bound threshold replay.
pub struct ThresholdReviewJob {
    job: ThresholdJob,
    samples: Option<(String, Vec<u32>)>,
}

/// Opaque worker result bound to the pending threshold ticket.
pub struct CheckedThresholdReview {
    checked: CheckedThreshold,
    comparisons: Vec<WidthComparison>,
}

/// Host-only preview data extracted after ticket and live-revision verification.
pub struct ThresholdReviewPreview {
    pub view: Node,
    pub comparisons: Vec<WidthComparison>,
}

impl ThresholdReviewJob {
    /// Execute optional neighboring width comparisons and full replay verification off the UI thread.
    pub fn run(self) -> Result<CheckedThresholdReview, ReviewError> {
        let mut comparisons = Vec::new();
        if let Some((prop, widths)) = &self.samples {
            for &width in widths {
                let (before, after) = self.job.sample_width(prop, width)?;
                comparisons.push(WidthComparison {
                    width,
                    before,
                    after,
                });
            }
        }
        let checked = self.job.run()?;
        Ok(CheckedThresholdReview {
            checked,
            comparisons,
        })
    }
}

enum State {
    Ready(ThresholdMode),
    Checking(PendingThreshold<'static>),
    Preview(Box<ThresholdPreview<'static>>),
    Approved(ThresholdEdit, Option<ThresholdUndo>),
    Written(ThresholdEdit, Option<ThresholdUndo>),
    Closed,
}

/// Generic host adapter for any module declaring a public `ui.width_decision`
/// threshold (e.g. Explorer's `file_size` rule), with zero app-specific dispatch.
pub struct ThresholdReviewAdapter {
    meta: ThresholdMeta,
    owner: String,
    revision: String,
    choice: Option<String>,
    grants: Vec<CaptureGrant<'static>>,
    samples: Option<(String, Vec<u32>)>,
    copy: ReviewCopy,
    state: State,
}

impl ThresholdReviewAdapter {
    pub fn new(
        mode: ThresholdMode,
        owner: impl Into<String>,
        revision: impl Into<String>,
        choice: Option<String>,
        grants: Vec<CaptureGrant<'static>>,
        copy: ReviewCopy,
    ) -> Result<Self, ReviewError> {
        let meta = mode.meta(choice.as_deref())?;
        Ok(Self {
            meta,
            owner: owner.into(),
            revision: revision.into(),
            choice,
            grants,
            samples: None,
            copy,
            state: State::Ready(mode),
        })
    }

    /// Evaluate additional prop widths on the worker alongside the live capture.
    #[must_use]
    pub fn with_width_samples(mut self, prop: impl Into<String>, widths: Vec<u32>) -> Self {
        self.samples = Some((prop.into(), widths));
        self
    }

    pub fn feature(&self) -> &str {
        &self.meta.feature
    }

    pub fn module(&self) -> &str {
        &self.meta.module
    }
}

impl ReviewAdapter for ThresholdReviewAdapter {
    type Checked = CheckedThresholdReview;
    type Inverse = ThresholdMode;
    type Job = ThresholdReviewJob;
    type Preview = ThresholdReviewPreview;

    fn prepare(&mut self, ws: &Workspace) -> Result<Self::Job, ReviewError> {
        let State::Ready(mode) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(ReviewError::Denied);
        };
        let (pending, job) = mode.prepare_local(
            ws,
            &self.owner,
            &self.revision,
            self.choice.as_deref(),
            &self.grants,
        )?;
        self.state = State::Checking(pending);
        Ok(ThresholdReviewJob {
            job,
            samples: self.samples.clone(),
        })
    }

    fn finish(
        &mut self,
        ws: &Workspace,
        checked: Self::Checked,
    ) -> Result<(ReviewSummary, Self::Preview), ReviewError> {
        let State::Checking(pending) = std::mem::replace(&mut self.state, State::Closed) else {
            return Err(ReviewError::Denied);
        };
        let preview = pending.finish(checked.checked)?;
        // Reject immediately if the picked mount or unmounted base changed during replay.
        preview.recheck(ws)?;
        let items = if checked.comparisons.is_empty() {
            let item =
                ReviewSummary::item_from_layout(preview.view(), &self.meta.feature, &self.copy)
                    .ok_or(ReviewError::Missing)?;
            vec![item]
        } else {
            let mut items = Vec::with_capacity(checked.comparisons.len());
            for comparison in &checked.comparisons {
                let item = ReviewSummary::item_from_layout(
                    &comparison.after,
                    &self.meta.feature,
                    &self.copy,
                )
                .ok_or(ReviewError::Missing)?;
                items.push(ReviewItem {
                    label: format!("{} pt", comparison.width),
                    detail: item.detail,
                });
            }
            items
        };
        let summary = ReviewSummary::for_threshold(
            self.meta.feature.clone(),
            self.meta.from,
            self.meta.to,
            self.meta.undo,
            &self.copy,
            items,
        );
        let view = preview.view().clone();
        self.state = State::Preview(Box::new(preview));
        Ok((summary, ThresholdReviewPreview {
            view,
            comparisons: checked.comparisons,
        }))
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
        let reload_check = preview.reload_check();
        let (patch, undo) = preview.approve(ws, current_source)?;
        self.state = State::Approved(reload_check, undo);
        Ok(ApprovedReview::new(
            patch,
            self.meta.module.clone(),
            self.meta.undo,
        ))
    }

    fn written(&mut self) -> Result<(), ReviewError> {
        let State::Approved(reload_check, undo) = std::mem::replace(&mut self.state, State::Closed)
        else {
            return Err(ReviewError::Denied);
        };
        self.state = State::Written(reload_check, undo);
        Ok(())
    }

    fn load_failed(&mut self) {
        self.state = State::Closed;
    }

    fn loaded(&mut self, ws: &Workspace) -> Result<Option<Self::Inverse>, ReviewError> {
        let State::Written(reload_check, undo) = std::mem::replace(&mut self.state, State::Closed)
        else {
            return Err(ReviewError::Denied);
        };
        reload_check.verify_loaded(ws, &self.grants)?;
        Ok(undo.map(ThresholdMode::Undo))
    }
}
