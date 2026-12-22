//! Coalesced change delivery. The projection is refreshed by the watching
//! worker, so a collection nobody watches costs nothing when it changes.
use {
    super::{
        CollectionEvent,
        handle::{Open, Refreshed},
    },
    crate::Error,
    std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// Blocking reads belong on a worker. After an error, reopen and seek.
pub struct CollectionWatch {
    open: Arc<Open>,
    after: u64,
    /// The change count an owner's error was already delivered for.
    failed: Option<u64>,
    cancelled: Arc<AtomicBool>,
}

impl CollectionWatch {
    pub(super) fn new(open: Arc<Open>, after: u64) -> Result<Self, Error> {
        // A future revision belongs to another handle.
        let revision = open.refresh()?.latest?.revision;
        if after > revision {
            return Err(Error::Invalid);
        }
        Ok(Self {
            open,
            after,
            failed: None,
            cancelled: Arc::default(),
        })
    }

    /// Wakes a blocked [`Self::recv`] from another thread.
    pub fn canceller(&self) -> CollectionWatchCanceller {
        CollectionWatchCanceller {
            open: self.open.clone(),
            cancelled: self.cancelled.clone(),
        }
    }

    pub fn try_recv(&mut self) -> Result<Option<CollectionEvent>, Error> {
        self.step().map(|(event, _)| event)
    }

    /// The next newer revision. An error from a closed, revoked or cancelled
    /// watch repeats. An owner's error, such as an unreadable folder, is
    /// delivered once: the next call waits for its recovery.
    pub fn recv(&mut self) -> Result<CollectionEvent, Error> {
        loop {
            let seen = match self.failed.take() {
                Some(seen) => seen,
                None => match self.step()? {
                    (Some(event), _) => return Ok(event),
                    (None, seen) => seen,
                },
            };
            self.open
                .wait(seen, || self.cancelled.load(Ordering::Acquire))?;
        }
    }

    fn step(&mut self) -> Result<(Option<CollectionEvent>, u64), Error> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(Error::Unavailable);
        }
        let Refreshed { seen, latest } = self.open.refresh()?;
        let latest = latest.inspect_err(|_| self.failed = Some(seen))?;
        self.failed = None;
        if latest.revision <= self.after {
            return Ok((None, seen));
        }
        let event = CollectionEvent {
            revision: latest.revision,
            total: latest.snapshot.len() as u64,
            gap: latest.revision - self.after > 1 || latest.gap > self.after,
        };
        self.after = latest.revision;
        Ok((Some(event), seen))
    }
}

#[derive(Clone)]
pub struct CollectionWatchCanceller {
    open: Arc<Open>,
    cancelled: Arc<AtomicBool>,
}

impl CollectionWatchCanceller {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.open.interrupt();
    }
}
