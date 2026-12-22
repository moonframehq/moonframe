//! One open query. Two locks, always taken in this order: `contents` for the
//! projection, then `signal`, which a notifying owner holds only for a moment.
use {
    super::{CollectionProjection, CollectionScope, CollectionSnapshot},
    crate::{Error, lock},
    std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
};

#[derive(Default)]
struct Signal {
    changes: u64,
    missed: bool,
    ended: Option<Error>,
}

#[derive(Default)]
struct Contents {
    projection: Option<Box<dyn CollectionProjection>>,
    snapshot: Option<Arc<dyn CollectionSnapshot>>,
    /// Set while a refresh failed. Old rows are not served meanwhile.
    failed: Option<Error>,
    revision: u64,
    /// Last revision that more than one change, or a lost one, led to.
    gap: u64,
    seen: u64,
}

pub(super) struct Latest {
    pub revision: u64,
    pub snapshot: Arc<dyn CollectionSnapshot>,
    /// Newest revision reached through a gap.
    pub gap: u64,
}

pub(super) struct Refreshed {
    /// Changes covered. Pass it to [`Open::wait`], so one reported (or taken
    /// up by another watch) in between is not slept through.
    pub seen: u64,
    pub latest: Result<Latest, Error>,
}

pub(super) struct Open {
    pub client: u64,
    pub grant: u64,
    pub source: u64,
    pub scope: CollectionScope,
    contents: Mutex<Contents>,
    signal: Mutex<Signal>,
    wake: Condvar,
}

impl Open {
    pub fn new(client: u64, grant: u64, source: u64, scope: CollectionScope) -> Self {
        Self {
            client,
            grant,
            source,
            scope,
            contents: Mutex::default(),
            signal: Mutex::default(),
            wake: Condvar::new(),
        }
    }

    /// Read the first contents. Changes reported since registration are
    /// counted again afterwards, so none is lost to the race.
    pub fn start(
        &self,
        mut projection: Box<dyn CollectionProjection>,
    ) -> Result<(u64, u64), Error> {
        let mut contents = lock(&self.contents);
        contents.seen = self.alive()?.changes;
        let snapshot = projection.refresh()?;
        // Revoked or disconnected while the source was reading.
        drop(self.alive()?);
        let total = snapshot.len() as u64;
        contents.projection = Some(projection);
        contents.snapshot = Some(snapshot);
        contents.revision = 1;
        Ok((1, total))
    }

    fn alive(&self) -> Result<MutexGuard<'_, Signal>, Error> {
        let signal = lock(&self.signal);
        signal.ended.map_or(Ok(signal), Err)
    }

    /// Fails with the reason once this handle has ended.
    pub fn check(&self) -> Result<(), Error> {
        self.alive().map(drop)
    }

    pub fn mark(&self, missed: bool) {
        let mut signal = lock(&self.signal);
        signal.changes += 1;
        signal.missed |= missed;
        self.wake.notify_all();
    }

    pub fn end(&self, code: Error) {
        lock(&self.signal).ended.get_or_insert(code);
        self.wake.notify_all();
    }

    /// Exactly this revision, or `Stale` as soon as a change was reported.
    /// A lookup does not refresh: only the caller may move to new contents.
    pub fn at(&self, revision: u64) -> Result<Arc<dyn CollectionSnapshot>, Error> {
        let contents = lock(&self.contents);
        let changes = self.alive()?.changes;
        if let Some(error) = contents.failed
            && changes == contents.seen
        {
            return Err(error);
        }
        if contents.revision != revision || changes != contents.seen {
            return Err(Error::Stale);
        }
        contents.snapshot.clone().ok_or(Error::Unavailable)
    }

    /// Move to the newest contents. An outer error ended this handle. An inner
    /// one is the owner's, for now.
    pub fn refresh(&self) -> Result<Refreshed, Error> {
        let mut contents = lock(&self.contents);
        let (changes, missed) = {
            let mut signal = self.alive()?;
            (signal.changes, std::mem::take(&mut signal.missed))
        };
        if changes != contents.seen {
            let gap = missed || changes - contents.seen > 1 || contents.failed.is_some();
            contents.seen = changes;
            let next = contents
                .projection
                .as_mut()
                .ok_or(Error::Unavailable)?
                .refresh();
            drop(self.alive()?);
            match next {
                Ok(next) => {
                    let same = contents
                        .snapshot
                        .as_ref()
                        .is_some_and(|old| Arc::ptr_eq(old, &next));
                    contents.failed = None;
                    if !same {
                        contents.snapshot = Some(next);
                        contents.revision += 1;
                        if gap {
                            contents.gap = contents.revision;
                        }
                    }
                },
                Err(error) => {
                    contents.failed = Some(error);
                    contents.snapshot = None;
                },
            }
        }
        let latest = match (contents.failed, &contents.snapshot) {
            (Some(error), _) => Err(error),
            (None, None) => Err(Error::Unavailable),
            (None, Some(snapshot)) => Ok(Latest {
                revision: contents.revision,
                snapshot: snapshot.clone(),
                gap: contents.gap,
            }),
        };
        Ok(Refreshed {
            seen: contents.seen,
            latest,
        })
    }

    /// Block until something newer than the last refresh was reported.
    /// `stop` is checked under the signal lock, so a canceller cannot be missed.
    pub fn wait(&self, seen: u64, stop: impl Fn() -> bool) -> Result<(), Error> {
        let mut signal = self.alive()?;
        loop {
            if stop() {
                return Err(Error::Unavailable);
            }
            if signal.changes != seen {
                return Ok(());
            }
            signal = self
                .wake
                .wait(signal)
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(code) = signal.ended {
                return Err(code);
            }
        }
    }

    pub fn interrupt(&self) {
        let _signal = lock(&self.signal);
        self.wake.notify_all();
    }
}
