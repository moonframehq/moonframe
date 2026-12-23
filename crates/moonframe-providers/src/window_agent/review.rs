//! Reusable host-side review controller, declarative summary UI contract, and
//! adapters for private layout offers, threshold edits, and local components.
//!
//! All reviewable targets share one monotonic lifecycle:
//! `Ready -> Checking -> Previewing -> Approved -> Written -> Loaded / Closed`.
//! The window thread never blocks on worker replay or disk I/O; only the
//! trusted host holds captures, previews, approval authority, and undo grants.

// keep-sorted start
mod bridge;
mod label;
mod layout;
mod local;
mod patch;
mod summary;
mod threshold;
// keep-sorted end

pub use {
    bridge::ReviewBridge,
    label::{InspectorEdit, LabelSource},
    layout::{LayoutPreviewViews, LayoutReviewAdapter},
    local::{LocalInverse, LocalReviewAdapter, LocalReviewJob, LocalReviewPreview},
    patch::{CheckedPatchReview, PatchReviewAdapter, PatchReviewJob, PatchReviewPreview},
    summary::{ReviewCopy, ReviewItem, ReviewSummary},
    threshold::{
        CheckedThresholdReview, ThresholdReviewAdapter, ThresholdReviewJob, ThresholdReviewPreview,
        WidthComparison,
    },
};

use {
    crate::{
        source_files::{CommitError, commit_reviewed},
        window_agent::proposal::ApprovedPatch,
    },
    moonframe_core::{CaptureError, Workspace},
    std::{io, path::PathBuf, sync::mpsc::Receiver},
};

/// Monotonic stage of a single host-side review decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReviewStage {
    Ready,
    Checking,
    Previewing,
    Approved,
    Written,
    Loaded,
    Closed,
}

/// Host-side review error distinguishing disk conflicts from stale peers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReviewError {
    #[error("review denied or invalid state transition")]
    Denied,
    #[error("live consumer or peer changed before completion")]
    Stale,
    #[error("on-disk source changed before approval")]
    Conflict,
    #[error("required capture, view, or consumer is missing")]
    Missing,
    #[error("candidate edit failed structural or layout verification")]
    Unsupported,
    #[error("review size or consumer limit exceeded")]
    Limit,
    #[error("underlying capture failed: {0}")]
    Capture(CaptureError),
}

impl From<CaptureError> for ReviewError {
    fn from(error: CaptureError) -> Self {
        match error {
            CaptureError::Denied => Self::Denied,
            CaptureError::Stale => Self::Stale,
            CaptureError::Missing => Self::Missing,
            CaptureError::Unsupported => Self::Unsupported,
            CaptureError::Limit => Self::Limit,
            other => Self::Capture(other),
        }
    }
}

/// Single-use host publication capability returned only after explicit approval.
pub struct ApprovedReview {
    patch: ApprovedPatch,
    publish_owner: String,
    undo: bool,
}

impl ApprovedReview {
    pub(crate) fn new(patch: ApprovedPatch, publish_owner: String, undo: bool) -> Self {
        Self {
            patch,
            publish_owner,
            undo,
        }
    }

    pub fn publish_owner(&self) -> &str {
        &self.publish_owner
    }

    pub fn is_undo(&self) -> bool {
        self.undo
    }

    pub fn patch(&self) -> &ApprovedPatch {
        &self.patch
    }

    pub fn into_patch(self) -> (String, ApprovedPatch) {
        (self.publish_owner, self.patch)
    }

    /// Publish the approved bytes through the conditional source-file worker.
    /// On platforms without exclusive rename, the worker returns
    /// [CommitError::Unsupported] without writing disk.
    pub fn commit(
        self,
        root: PathBuf,
        wake: impl FnOnce() + Send + 'static,
    ) -> io::Result<Receiver<Result<(), CommitError>>> {
        commit_reviewed(root, &self.publish_owner, self.patch, wake)
    }
}

/// Pluggable host review policy driven by Luau declarations and host grants.
/// Implementors bind one offer kind (private layout offer, threshold edit, or
/// local component change) without app-specific switches in the controller.
pub trait ReviewAdapter: Sized {
    /// Owned, `Send + 'static` worker replay job with no live workspace refs.
    type Job: Send + 'static;
    /// Opaque worker verification output bound to the host's ticket.
    type Checked: Send + 'static;
    /// Host-only preview payload (inert workspaces, width samples, or views).
    type Preview;
    /// Single-use inverse grant returned after verified reload for selective undo.
    type Inverse;

    /// Snapshot live draws on the window thread without running candidate Luau.
    fn prepare(&mut self, ws: &Workspace) -> Result<Self::Job, ReviewError>;

    /// Validate worker output against live consumers and build the declarative UI summary.
    fn finish(
        &mut self,
        ws: &Workspace,
        checked: Self::Checked,
    ) -> Result<(ReviewSummary, Self::Preview), ReviewError>;

    /// Decline the pending review cleanly without writing disk.
    fn reject(&mut self);

    /// Revalidate disk baseline bytes and every live consumer at explicit approval.
    fn approve(
        &mut self,
        ws: &Workspace,
        current_source: &str,
    ) -> Result<ApprovedReview, ReviewError>;

    /// Record host attestation after `commit_reviewed` succeeds on disk.
    fn written(&mut self) -> Result<(), ReviewError>;

    /// Record a host-observed reload failure after publication.
    fn load_failed(&mut self);

    /// Verify every consumer loaded the new revision and written bytes, issuing the inverse grant.
    fn loaded(&mut self, ws: &Workspace) -> Result<Option<Self::Inverse>, ReviewError>;
}

/// Monotonic host-side state machine shared by Explorer, Relay, Studio, and future apps.
pub struct ReviewController<A: ReviewAdapter> {
    adapter: A,
    stage: ReviewStage,
    summary: Option<ReviewSummary>,
}

impl<A: ReviewAdapter> ReviewController<A> {
    pub fn new(adapter: A) -> Self {
        Self {
            adapter,
            stage: ReviewStage::Ready,
            summary: None,
        }
    }

    pub fn stage(&self) -> ReviewStage {
        self.stage
    }

    pub fn summary(&self) -> Option<&ReviewSummary> {
        self.summary.as_ref()
    }

    pub fn adapter(&self) -> &A {
        &self.adapter
    }

    pub fn adapter_mut(&mut self) -> &mut A {
        &mut self.adapter
    }

    /// Snapshot current live consumers on the window thread and return a `Send` replay job.
    pub fn prepare(&mut self, ws: &Workspace) -> Result<A::Job, ReviewError> {
        if self.stage != ReviewStage::Ready {
            return Err(ReviewError::Denied);
        }
        match self.adapter.prepare(ws) {
            Ok(job) => {
                self.stage = ReviewStage::Checking;
                Ok(job)
            },
            Err(err) => {
                self.close();
                Err(err)
            },
        }
    }

    /// Accept checked worker output on the window thread, revalidating live consumers.
    pub fn finish(
        &mut self,
        ws: &Workspace,
        checked: A::Checked,
    ) -> Result<(&ReviewSummary, A::Preview), ReviewError> {
        if self.stage != ReviewStage::Checking {
            return Err(ReviewError::Denied);
        }
        match self.adapter.finish(ws, checked) {
            Ok((summary, preview)) => {
                self.stage = ReviewStage::Previewing;
                let summary = self.summary.insert(summary);
                Ok((summary, preview))
            },
            Err(err) => {
                self.close();
                Err(err)
            },
        }
    }

    /// Explicitly decline the review or discard a failed worker replay.
    pub fn reject(&mut self) {
        if matches!(
            self.stage,
            ReviewStage::Ready | ReviewStage::Checking | ReviewStage::Previewing
        ) {
            self.close();
        }
    }

    /// Consume the single-use preview after rechecking disk bytes and every consumer.
    pub fn approve(
        &mut self,
        ws: &Workspace,
        current_source: &str,
    ) -> Result<ApprovedReview, ReviewError> {
        if self.stage != ReviewStage::Previewing {
            return Err(ReviewError::Denied);
        }
        match self.adapter.approve(ws, current_source) {
            Ok(approved) => {
                self.stage = ReviewStage::Approved;
                Ok(approved)
            },
            Err(err) => {
                self.stage = ReviewStage::Closed;
                self.summary = None;
                Err(err)
            },
        }
    }

    /// Call only after the host's publication worker reports success.
    pub fn written(&mut self) -> Result<(), ReviewError> {
        if self.stage != ReviewStage::Approved {
            return Err(ReviewError::Denied);
        }
        match self.adapter.written() {
            Ok(()) => {
                self.stage = ReviewStage::Written;
                Ok(())
            },
            Err(err) => {
                self.stage = ReviewStage::Closed;
                Err(err)
            },
        }
    }

    /// Report a host-observed reload failure after publication.
    pub fn load_failed(&mut self) {
        if self.stage == ReviewStage::Written {
            self.stage = ReviewStage::Closed;
            self.adapter.load_failed();
        }
    }

    /// Verify every consumer loaded the written bytes and return the single-use inverse grant.
    pub fn loaded(&mut self, ws: &Workspace) -> Result<Option<A::Inverse>, ReviewError> {
        if self.stage != ReviewStage::Written {
            return Err(ReviewError::Denied);
        }
        match self.adapter.loaded(ws) {
            Ok(inverse) => {
                self.stage = ReviewStage::Loaded;
                Ok(inverse)
            },
            Err(err) => {
                self.stage = ReviewStage::Closed;
                Err(err)
            },
        }
    }

    fn close(&mut self) {
        self.stage = ReviewStage::Closed;
        self.summary = None;
        self.adapter.reject();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
