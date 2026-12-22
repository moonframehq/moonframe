//! One revision, held still. Several pages and a seek from the same view always
//! agree, however often the owner reports changes meanwhile.
use {
    super::{
        CollectionAnchor, CollectionPage, CollectionSnapshot, CollectionState, MAX_COLLECTION_PAGE,
        handle::Open,
    },
    crate::Error,
    std::sync::Arc,
};

/// Made by [`CollectionClient::latest`](super::CollectionClient::latest). It
/// cannot become stale, only outdated: a watch still reports newer contents.
/// It carries no authority of its own. Once the handle ends, so does this.
pub struct CollectionView {
    open: Arc<Open>,
    state: CollectionState,
    snapshot: Arc<dyn CollectionSnapshot>,
}

impl CollectionView {
    pub(super) fn new(
        open: Arc<Open>,
        state: CollectionState,
        snapshot: Arc<dyn CollectionSnapshot>,
    ) -> Self {
        Self {
            open,
            state,
            snapshot,
        }
    }

    pub fn state(&self) -> &CollectionState {
        &self.state
    }

    /// Up to [`MAX_COLLECTION_PAGE`] items from `start`. `start` may equal the
    /// total, which gives an empty last page.
    pub fn page(&self, start: u64, count: usize) -> Result<CollectionPage, Error> {
        if count == 0 || count > MAX_COLLECTION_PAGE {
            return Err(Error::Invalid);
        }
        self.open.check()?;
        let total = self.snapshot.len();
        let first = usize::try_from(start)
            .ok()
            .filter(|first| *first <= total)
            .ok_or(Error::Invalid)?;
        let last = first.saturating_add(count).min(total);
        let items = (first..last)
            .map(|index| self.snapshot.item(index).ok_or(Error::Unavailable))
            .collect::<Result<Vec<_>, _>>()?;
        // Revoked while the items were built.
        self.open.check()?;
        Ok(CollectionPage {
            revision: self.state.revision,
            start,
            items,
            next: (last < total).then_some(last as u64),
            total: total as u64,
        })
    }

    /// Where the anchored object is. `None` means it is gone or was replaced:
    /// select nothing, and never the row at its old offset.
    pub fn seek(&self, anchor: &CollectionAnchor) -> Result<Option<u64>, Error> {
        anchor.validate()?;
        if self.open.scope != anchor.scope {
            return Err(Error::Invalid);
        }
        self.open.check()?;
        let found = self.snapshot.find(&anchor.item).map(|index| index as u64);
        self.open.check()?;
        Ok(found)
    }
}
