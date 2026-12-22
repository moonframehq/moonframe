//! Coalescing, visibility-gated subscriptions for connected component views.
//!
//! Hidden mounts receive zero wakeups and trigger zero redraws. Showing a mount
//! again delivers one coalesced latest snapshot if newer than `after`.
//! Dropping a subscription or unmounting a view never cancels playback.
use {
    crate::{
        Error, OperationId, Sequence,
        component::{TransportSnapshot, TransportState},
        lock,
    },
    std::{
        sync::{
            Arc, Condvar, Mutex, PoisonError, Weak,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    },
};

struct ExportLatest {
    snapshot: TransportSnapshot,
    open: bool,
    mounts: Vec<Weak<MountState>>,
}

pub(crate) struct SharedExport {
    latest: Mutex<ExportLatest>,
}

impl SharedExport {
    pub(crate) fn new(snapshot: TransportSnapshot) -> Arc<Self> {
        Arc::new(Self {
            latest: Mutex::new(ExportLatest {
                snapshot,
                open: true,
                mounts: Vec::new(),
            }),
        })
    }

    pub(crate) fn snapshot(&self) -> TransportSnapshot {
        lock(&self.latest).snapshot.clone()
    }

    pub(crate) fn is_open(&self) -> bool {
        lock(&self.latest).open
    }

    pub(crate) fn attach(&self, mount: &Arc<MountState>) {
        let mut latest = lock(&self.latest);
        latest.mounts.retain(|weak| weak.strong_count() > 0);
        latest.mounts.push(Arc::downgrade(mount));
    }

    pub(crate) fn detach(&self, mount: &Arc<MountState>) {
        let mut latest = lock(&self.latest);
        latest
            .mounts
            .retain(|weak| weak.upgrade().is_some_and(|m| !Arc::ptr_eq(&m, mount)));
    }

    /// Coalesce into one latest snapshot. Never overwrite a confirmed terminal
    /// state with progress or non-terminal updates.
    pub(crate) fn publish(&self, next: TransportSnapshot) -> Option<TransportSnapshot> {
        self.publish_if_current(next, None)
    }

    /// A controller may publish new state while a command is in flight.
    /// Check the original sequence and publish under the same lock.
    pub(crate) fn publish_if_current(
        &self,
        mut next: TransportSnapshot,
        expected: Option<Sequence>,
    ) -> Option<TransportSnapshot> {
        let mut latest = lock(&self.latest);
        if !latest.open
            || latest.snapshot.state.is_terminal()
            || latest.snapshot.state == TransportState::Unknown
            || latest.snapshot.op != next.op
            || expected.is_some_and(|seq| seq != latest.snapshot.seq)
        {
            return None;
        }
        next.version = latest.snapshot.version;
        next.position_frames = next.position_frames.min(next.total_frames);
        let unchanged = latest.snapshot.state == next.state
            && latest.snapshot.position_frames == next.position_frames
            && latest.snapshot.total_frames == next.total_frames
            && latest.snapshot.sample_rate == next.sample_rate
            && latest.snapshot.code == next.code;
        if unchanged {
            return None;
        }
        next.seq = latest.snapshot.seq.saturating_add(1);
        let terminal = next.state.is_terminal() || next.state == TransportState::Unknown;
        latest.snapshot = next.clone();
        let mounts: Vec<Arc<MountState>> = latest.mounts.iter().filter_map(Weak::upgrade).collect();
        drop(latest);
        for mount in mounts {
            if terminal {
                // Terminal transitions must wake hidden and incompatible mounts
                // blocked in recv() so they unblock cleanly without hanging.
                mount.wake_all();
            } else {
                mount.notify_if_visible();
            }
        }
        Some(next)
    }

    pub(crate) fn disconnect(&self) {
        let mut latest = lock(&self.latest);
        if !latest.snapshot.state.is_terminal() && latest.snapshot.state != TransportState::Unknown
        {
            latest.snapshot.seq = latest.snapshot.seq.saturating_add(1);
            latest.snapshot.state = TransportState::Unknown;
            latest.snapshot.code = Some(Error::Unavailable);
        }
        latest.open = false;
        let mounts: Vec<Arc<MountState>> = latest.mounts.iter().filter_map(Weak::upgrade).collect();
        drop(latest);
        for mount in mounts {
            mount.wake_all();
        }
    }

    pub(crate) fn close(&self) {
        let mut latest = lock(&self.latest);
        latest.open = false;
        let mounts: Vec<Arc<MountState>> = latest.mounts.iter().filter_map(Weak::upgrade).collect();
        drop(latest);
        for mount in mounts {
            mount.wake_all();
        }
    }
}

struct MountFlags {
    visible: bool,
    active: bool,
    revoked: bool,
}

pub(crate) struct MountState {
    flags: Mutex<MountFlags>,
    wake: Condvar,
    compatible: bool,
    op: OperationId,
    version: u16,
    visible_fast: AtomicBool,
}

impl MountState {
    pub(crate) fn new(visible: bool, compatible: bool, op: OperationId, version: u16) -> Arc<Self> {
        Arc::new(Self {
            flags: Mutex::new(MountFlags {
                visible,
                active: true,
                revoked: false,
            }),
            wake: Condvar::new(),
            compatible,
            op,
            version,
            visible_fast: AtomicBool::new(visible),
        })
    }

    pub(crate) fn is_active(&self) -> bool {
        let flags = lock(&self.flags);
        flags.active && !flags.revoked
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.visible_fast.load(Ordering::Acquire)
    }

    pub(crate) fn unavailable_snapshot(&self, code: Error) -> TransportSnapshot {
        TransportSnapshot::unavailable(self.op, self.version, code)
    }

    pub(crate) fn set_visible(&self, visible: bool, _shared: &SharedExport) {
        let mut flags = lock(&self.flags);
        if flags.visible == visible {
            return;
        }
        flags.visible = visible;
        self.visible_fast.store(visible, Ordering::Release);
        if visible {
            self.wake.notify_all();
        }
    }

    pub(crate) fn notify_if_visible(&self) {
        if !self.visible_fast.load(Ordering::Acquire) {
            return;
        }
        let flags = lock(&self.flags);
        if flags.visible {
            self.wake.notify_all();
        }
    }

    pub(crate) fn wake_all(&self) {
        let _flags = lock(&self.flags);
        self.wake.notify_all();
    }

    pub(crate) fn revoke(&self) {
        let mut flags = lock(&self.flags);
        flags.revoked = true;
        flags.active = false;
        self.wake.notify_all();
    }

    pub(crate) fn unmount(&self) {
        let mut flags = lock(&self.flags);
        flags.active = false;
        self.wake.notify_all();
    }
}

/// Worker-side subscription for one mounted component view.
/// Coalesces updates and produces zero wakeups while the mount is hidden.
pub struct TransportSubscription {
    shared: Arc<SharedExport>,
    mount: Arc<MountState>,
    after: Sequence,
    delivered_incompatible: bool,
}

impl TransportSubscription {
    pub(crate) fn new(shared: Arc<SharedExport>, mount: Arc<MountState>, after: Sequence) -> Self {
        Self {
            shared,
            mount,
            after,
            delivered_incompatible: false,
        }
    }

    pub fn try_recv(&mut self) -> Result<Option<TransportSnapshot>, Error> {
        self.next_snapshot(None)
    }

    pub fn recv(&mut self) -> Result<TransportSnapshot, Error> {
        self.next_snapshot(Some(None))?.ok_or(Error::Unavailable)
    }

    pub fn recv_timeout(&mut self, timeout: Duration) -> Result<Option<TransportSnapshot>, Error> {
        self.next_snapshot(Some(Some(Instant::now() + timeout)))
    }

    fn next_snapshot(
        &mut self,
        wait: Option<Option<Instant>>,
    ) -> Result<Option<TransportSnapshot>, Error> {
        let mut flags = lock(&self.mount.flags);
        loop {
            if !self.mount.compatible {
                if !flags.active || flags.revoked {
                    return Err(Error::Unavailable);
                }
                let (open, terminal) = {
                    let latest = lock(&self.shared.latest);
                    (
                        latest.open,
                        latest.snapshot.state.is_terminal()
                            || latest.snapshot.state == TransportState::Unknown,
                    )
                };
                if flags.visible && !self.delivered_incompatible {
                    self.delivered_incompatible = true;
                    return Ok(Some(self.mount.unavailable_snapshot(Error::Unsupported)));
                }
                if !open || terminal {
                    return Err(Error::Unavailable);
                }
                match wait {
                    None => return Ok(None),
                    Some(None) => {
                        flags = self
                            .mount
                            .wake
                            .wait(flags)
                            .unwrap_or_else(PoisonError::into_inner);
                        continue;
                    },
                    Some(Some(deadline)) => {
                        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                            return Ok(None);
                        };
                        let (next, _) = self
                            .mount
                            .wake
                            .wait_timeout(flags, rem)
                            .unwrap_or_else(PoisonError::into_inner);
                        flags = next;
                        continue;
                    },
                }
            }

            if !flags.active || flags.revoked {
                let (snapshot, open) = {
                    let latest = lock(&self.shared.latest);
                    (latest.snapshot.clone(), latest.open)
                };
                if !open
                    && flags.visible
                    && !flags.revoked
                    && snapshot.seq > self.after
                    && (snapshot.state.is_terminal() || snapshot.state == TransportState::Unknown)
                {
                    self.after = snapshot.seq;
                    return Ok(Some(snapshot));
                }
                return Err(Error::Unavailable);
            }
            let (snapshot, open) = {
                let latest = lock(&self.shared.latest);
                (latest.snapshot.clone(), latest.open)
            };
            if flags.visible && snapshot.seq > self.after {
                self.after = snapshot.seq;
                return Ok(Some(snapshot));
            }
            if !open || snapshot.state.is_terminal() || snapshot.state == TransportState::Unknown {
                return Err(Error::Unavailable);
            }
            match wait {
                None => return Ok(None),
                Some(None) => {
                    flags = self
                        .mount
                        .wake
                        .wait(flags)
                        .unwrap_or_else(PoisonError::into_inner);
                },
                Some(Some(deadline)) => {
                    let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                        return Ok(None);
                    };
                    let (next, _) = self
                        .mount
                        .wake
                        .wait_timeout(flags, rem)
                        .unwrap_or_else(PoisonError::into_inner);
                    flags = next;
                },
            }
        }
    }
}
