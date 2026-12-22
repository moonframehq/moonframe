//! The way back from a published edit: the same review, the other way round.
use {
    crate::desktop::review::{LayoutEdit, LayoutReview, revision_of},
    moonframe_desktop::{
        Applied, Error, Inverse, InverseEffect, ItemFailure, Revision, UndoTarget,
    },
    std::sync::Arc,
};

/// The component's source decides its layout revision. Typing, a seek or any
/// other state change leaves it alone.
impl UndoTarget for LayoutReview {
    fn revision(&self) -> Result<Revision, Error> {
        revision_of(&self.source()?)
    }
}

pub(super) struct LayoutInverse {
    review: Arc<LayoutReview>,
    edit: LayoutEdit,
}

impl LayoutInverse {
    pub(super) fn new(review: Arc<LayoutReview>, edit: LayoutEdit) -> Self {
        Self { review, edit }
    }

    fn unchanged(&self) -> Result<(), Error> {
        if self.review.source()? != self.edit.before {
            return Err(Error::Stale);
        }
        Ok(())
    }
}

impl Inverse for LayoutInverse {
    fn effect(&self) -> InverseEffect {
        InverseEffect::Guarded
    }

    fn check(&self, _: &Revision) -> Vec<ItemFailure> {
        let failed = self.unchanged().err();
        failed
            .map(|code| ItemFailure::new(&self.review.subject, code))
            .into_iter()
            .collect()
    }

    /// The person's Undo approves this one reversal of what they reviewed.
    /// It still needs edit access, every consumer and unchanged source.
    fn apply(&mut self, expected: &Revision) -> Result<Applied, Error> {
        let review = &self.review;
        let bridge = &mut review.bridge();
        self.unchanged()?;
        if review.revision()? != *expected {
            return Err(Error::Stale);
        }
        let explained = review.explain_first(bridge)?;
        let (ticket, _) = review.propose(bridge, explained, self.edit.clone(), true)?;
        let failures = review
            .publish(bridge, ticket)?
            .err()
            .map(|code| ItemFailure::new(&review.subject, code))
            .into_iter()
            .collect();
        Ok(Applied {
            revision: revision_of(&self.edit.after)?,
            failures,
            redo: Some(Box::new(Self::new(
                review.clone(),
                self.edit.clone().reversed(),
            ))),
            remaining: None,
        })
    }
}
