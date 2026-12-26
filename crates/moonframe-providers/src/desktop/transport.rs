//! Live connected component transport runtime for one active preview session.
//!
//! Coordinates `ComponentRegistry` exports, per-view mounts, visibility-gated
//! coalesced fan-out, revocation, disconnect cleanup and non-blocking worker
//! command dispatch. Never blocks the UI thread and runs zero idle polling.
use {
    super::{Reply, SendReply},
    moonframe_core::Data,
    moonframe_desktop::{
        ComponentExport, ComponentRegistry, ComponentSpec, Error, MountBinding, MountId,
        MountedComponent, OperationId, PLAYER_TRANSPORT_VERSION, Sequence, TransportCommand,
        TransportCommandKind, TransportController, TransportSnapshot, TransportState,
    },
    std::{
        collections::BTreeMap,
        sync::{
            Arc, Mutex, MutexGuard,
            atomic::{AtomicBool, Ordering},
            mpsc::{self, SyncSender},
        },
        thread,
    },
};

mod requests;

const CONTROL_QUEUE_CAP: usize = 16;

/// Public playhead snapshot emitted by a controlled playback backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaybackStatus {
    pub playing: bool,
    pub position: u64,
    pub total: u64,
    pub sample_rate: u32,
}

/// Worker-side transport controls for one live preview stream.
pub trait PlaybackControl: Send + Sync {
    fn pause(&self) -> Result<(), Error>;
    fn resume(&self) -> Result<(), Error>;
    fn seek(&self, frame: u64) -> Result<(), Error>;
    fn cancel(&self);
}

/// Opt-in controlled playback entry point. Runs on the preview worker thread.
pub type ControlledPlay = fn(
    &[u8],
    &str,
    &AtomicBool,
    &dyn Fn(Arc<dyn PlaybackControl>),
    &dyn Fn(PlaybackStatus),
) -> Result<moonframe_desktop::State, Error>;

struct BackendController {
    latest: Mutex<TransportSnapshot>,
    control: Arc<dyn PlaybackControl>,
}

impl BackendController {
    fn new(initial: TransportSnapshot, control: Arc<dyn PlaybackControl>) -> Arc<Self> {
        Arc::new(Self {
            latest: Mutex::new(initial),
            control,
        })
    }

    fn update_cached(&self, next: TransportSnapshot) {
        if let Ok(mut guard) = self.latest.lock() {
            *guard = next;
        }
    }
}

impl TransportController for BackendController {
    fn snapshot(&self) -> TransportSnapshot {
        self.latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn control(&self, command: TransportCommand) -> Result<TransportSnapshot, Error> {
        match command {
            TransportCommand::Pause => self.control.pause()?,
            TransportCommand::Resume => self.control.resume()?,
            TransportCommand::Seek { frame } => self.control.seek(frame)?,
            TransportCommand::Stop => self.control.cancel(),
        }
        Ok(self.snapshot())
    }
}

struct ActiveMount {
    owner: String,
    generation: u64,
    mounted: MountedComponent,
    send: SendReply,
    last_sent_seq: Sequence,
}

impl ActiveMount {
    fn reply(&self, id: &str, op: &str, snapshot: &TransportSnapshot) -> Reply {
        transport_reply(
            &self.owner,
            self.generation,
            id,
            op,
            snapshot,
            self.mounted.allowed_commands(),
        )
    }

    /// The reply `snapshot` calls for, unless this view has seen it.
    fn reply_if_new(&mut self, id: &str, op: &str, snapshot: &TransportSnapshot) -> Option<Reply> {
        if snapshot.seq <= self.last_sent_seq {
            return None;
        }
        self.last_sent_seq = snapshot.seq;
        Some(self.reply(id, op, snapshot))
    }
}

struct LiveInner {
    registry: ComponentRegistry,
    export: Option<ComponentExport>,
    controller: Option<Arc<BackendController>>,
    stopping: Arc<AtomicBool>,
    cmd_tx: Option<SyncSender<(String, TransportCommand)>>,
    mounts: BTreeMap<String, ActiveMount>,
    // Hidden views get a final reply on Show, without retaining a live controller.
    deferred: BTreeMap<String, Reply>,
    closed: bool,
}

/// Shared runtime state for one active preview's connected transport views.
pub(super) struct LiveTransport {
    op: String,
    real_op: OperationId,
    owner: String,
    owner_generation: u64,
    primary_send: SendReply,
    inner: Mutex<LiveInner>,
}

impl LiveTransport {
    pub(super) fn new(
        op: String,
        owner: String,
        owner_generation: u64,
        primary_send: SendReply,
    ) -> Arc<Self> {
        let real_op = OperationId::random();
        Arc::new(Self {
            op,
            real_op,
            owner,
            owner_generation,
            primary_send,
            inner: Mutex::new(LiveInner {
                registry: ComponentRegistry::new(),
                export: None,
                controller: None,
                stopping: Arc::new(AtomicBool::new(false)),
                cmd_tx: None,
                mounts: BTreeMap::new(),
                deferred: BTreeMap::new(),
                closed: false,
            }),
        })
    }

    pub(super) fn op(&self) -> &str {
        &self.op
    }

    fn inner(&self) -> MutexGuard<'_, LiveInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Wake the command worker by closing its channel. The backend can be
    /// blocked on a socket, so cancellation must never call it on the UI thread.
    pub(super) fn cancel_backend(&self) {
        let mut guard = self.inner();
        guard.stopping.store(true, Ordering::Release);
        guard.cmd_tx.take();
    }

    /// Called on the preview worker once the backend confirms Running.
    /// Exports `player.transport` v1 and mounts the initiating owner's primary view.
    pub(super) fn activate(self: &Arc<Self>, control: Arc<dyn PlaybackControl>) {
        let initial = TransportSnapshot::initial(
            self.real_op,
            PLAYER_TRANSPORT_VERSION,
            TransportState::Playing,
            0,
            0,
            0,
        );
        let controller = BackendController::new(initial, control.clone());
        let (tx, rx) = mpsc::sync_channel::<(String, TransportCommand)>(CONTROL_QUEUE_CAP);
        let worker_control = control.clone();
        let live = Arc::downgrade(self);
        let stopping = self.inner().stopping.clone();
        let worker = thread::Builder::new()
            .name("desktop-transport-ctrl".into())
            .spawn(move || {
                while let Ok((mount, command)) = rx.recv() {
                    if stopping.load(Ordering::Acquire) {
                        break;
                    }
                    // Remount, close or revocation may have overtaken queued work.
                    let Some(session) = live.upgrade() else {
                        break;
                    };
                    let valid = session.inner().mounts.contains_key(&mount);
                    if !valid {
                        continue;
                    }
                    let result = match command {
                        TransportCommand::Pause => worker_control.pause(),
                        TransportCommand::Resume => worker_control.resume(),
                        TransportCommand::Seek { frame } => worker_control.seek(frame),
                        TransportCommand::Stop => {
                            worker_control.cancel();
                            return;
                        },
                    };
                    if result.is_err() {
                        worker_control.cancel();
                        return;
                    }
                }
                if stopping.load(Ordering::Acquire) {
                    worker_control.cancel();
                }
            });
        if worker.is_err() {
            // Activation runs on the preview worker.
            control.cancel();
            return;
        }
        let mut guard = self.inner();
        if guard.closed || guard.stopping.load(Ordering::Acquire) {
            return;
        }
        let Ok(export) = guard.registry.export(
            "player",
            ComponentSpec::player_transport(),
            self.real_op,
            controller.clone(),
        ) else {
            return;
        };
        let initial_snapshot = export.snapshot();
        guard.controller = Some(controller);
        guard.cmd_tx = Some(tx);

        // Automatically mount the primary view for the initiating owner.
        if let Ok(binding) = MountBinding::controlled(&self.owner, all_commands())
            && let Ok(mounted) = guard.registry.mount(&export, binding)
        {
            let mount_id = mounted.id().as_str().to_owned();
            let reply = transport_reply(
                &self.owner,
                self.owner_generation,
                &mount_id,
                &self.op,
                &initial_snapshot,
                mounted.allowed_commands(),
            );
            guard.mounts.insert(mount_id, ActiveMount {
                owner: self.owner.clone(),
                generation: self.owner_generation,
                mounted,
                send: self.primary_send.clone(),
                last_sent_seq: initial_snapshot.seq,
            });
            let send = self.primary_send.clone();
            guard.export = Some(export);
            drop(guard);
            send(reply);
            return;
        }
        guard.export = Some(export);
    }

    /// Called on the preview worker whenever the backend emits a new playhead
    /// or pause/resume/seek status. Fans out only to visible mounts.
    pub(super) fn update_status(&self, status: PlaybackStatus) {
        let mut guard = self.inner();
        if guard.closed {
            return;
        }
        let Some(export) = guard.export.as_ref() else {
            return;
        };
        let next = TransportSnapshot {
            op: self.real_op,
            seq: export.snapshot().seq,
            version: PLAYER_TRANSPORT_VERSION,
            state: if status.playing {
                TransportState::Playing
            } else {
                TransportState::Paused
            },
            position_frames: status.position.min(status.total),
            total_frames: status.total,
            sample_rate: status.sample_rate,
            code: None,
        };
        if let Some(controller) = guard.controller.as_ref() {
            controller.update_cached(next.clone());
        }
        let Some(published) = export.publish(next) else {
            return;
        };
        let deliveries = collect_visible_deliveries(&mut guard.mounts, &self.op, &published);
        drop(guard);
        for (send, reply) in deliveries {
            send(reply);
        }
    }

    /// Called on the preview worker when playback finishes, cancels, fails or
    /// disconnects. Notifies visible mounts once, then drops export and worker.
    pub(super) fn finish(&self, state: TransportState, code: Option<Error>) {
        let mut guard = self.inner();
        if guard.closed {
            return;
        }
        guard.closed = true;
        guard.cmd_tx = None;
        guard.controller = None;
        let mut deliveries = Vec::new();
        if let Some(export) = guard.export.take() {
            let current = export.snapshot();
            let final_snapshot = if state == TransportState::Unknown {
                export.disconnect();
                export.snapshot()
            } else {
                let terminal = TransportSnapshot {
                    op: self.real_op,
                    seq: current.seq,
                    version: PLAYER_TRANSPORT_VERSION,
                    state,
                    position_frames: if state == TransportState::Completed {
                        current.total_frames
                    } else {
                        current.position_frames
                    },
                    total_frames: current.total_frames,
                    sample_rate: current.sample_rate,
                    code,
                };
                export.publish(terminal).unwrap_or(current)
            };
            deliveries = collect_visible_deliveries(&mut guard.mounts, &self.op, &final_snapshot);
            for (id, active) in std::mem::take(&mut guard.mounts) {
                if !active.mounted.is_visible() {
                    let reply = transport_reply(
                        &active.owner,
                        active.generation,
                        &id,
                        &self.op,
                        &final_snapshot,
                        &Default::default(),
                    );
                    guard.deferred.insert(id, reply);
                }
            }
            drop(export);
        } else {
            guard.mounts.clear();
        }
        drop(guard);
        for (send, reply) in deliveries {
            send(reply);
        }
    }

    /// Unmount every view belonging to `owner` (for example when its mod window closes).
    /// Leaves audio playback and sibling views running uninterrupted.
    pub(super) fn unmount_owner(&self, owner: &str) {
        let mut guard = self.inner();
        guard.mounts.retain(|_, active| active.owner != owner);
        guard.deferred.retain(|_, reply| reply.owner != owner);
    }

    /// Explicitly revoke one mount by ID, notifying it if visible without
    /// affecting sibling views or audio playback.
    pub(super) fn revoke_mount(&self, mount_id: &str) -> bool {
        let mut guard = self.inner();
        let Some(active) = guard.mounts.remove(mount_id) else {
            return false;
        };
        if let Ok(id) = MountId::new(mount_id) {
            guard.registry.revoke_mount(&id);
        }
        let reply = error_reply(
            &active.owner,
            active.generation,
            &self.op,
            Some(mount_id),
            Error::Denied,
        );
        if active.mounted.is_visible() {
            drop(guard);
            (active.send)(reply);
        } else {
            guard.deferred.insert(mount_id.to_owned(), reply);
        }
        true
    }
}

fn all_commands() -> [TransportCommandKind; 4] {
    [
        TransportCommandKind::Pause,
        TransportCommandKind::Resume,
        TransportCommandKind::Seek,
        TransportCommandKind::Stop,
    ]
}

fn collect_visible_deliveries(
    mounts: &mut BTreeMap<String, ActiveMount>,
    op: &str,
    snapshot: &TransportSnapshot,
) -> Vec<(SendReply, Reply)> {
    mounts
        .iter_mut()
        .filter(|(_, active)| active.mounted.is_visible())
        .filter_map(|(id, active)| {
            let reply = active.reply_if_new(id, op, snapshot)?;
            Some((active.send.clone(), reply))
        })
        .collect()
}

// Assign before releasing the mount lock. Delivery races between the UI
// and playback worker, and a replacement mount may have the same snapshot seq.
fn reply_order() -> Data {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed).to_string().into()
}

fn transport_reply(
    owner: &str,
    generation: u64,
    mount: &str,
    op: &str,
    snapshot: &TransportSnapshot,
    allowed: &std::collections::BTreeSet<TransportCommandKind>,
) -> Reply {
    let commands = Data::map(allowed.iter().map(|cmd| (cmd.as_str(), Data::Bool(true))));
    let payload = Data::map([
        ("order", reply_order()),
        ("mount", mount.into()),
        ("op", op.into()),
        ("seq", snapshot.seq.to_string().into()),
        ("version", Data::Integer(i64::from(snapshot.version))),
        ("state", snapshot.state.as_str().into()),
        ("position", Data::Integer(snapshot.position_frames as i64)),
        ("duration", Data::Integer(snapshot.total_frames as i64)),
        (
            "sample_rate",
            Data::Integer(i64::from(snapshot.sample_rate)),
        ),
        ("commands", commands),
        ("code", snapshot.code.map_or(Data::Nil, |e| e.code().into())),
    ]);
    Reply {
        owner: owner.into(),
        generation,
        data: Data::map([("desktop", Data::map([("transport", payload)]))]),
    }
}

pub(super) fn error_reply(
    owner: &str,
    generation: u64,
    op: &str,
    mount: Option<&str>,
    code: Error,
) -> Reply {
    let payload = Data::map([
        ("order", reply_order()),
        ("mount", mount.map_or(Data::Nil, Data::from)),
        ("op", op.into()),
        ("seq", "0".into()),
        (
            "version",
            Data::Integer(i64::from(PLAYER_TRANSPORT_VERSION)),
        ),
        ("state", TransportState::Unavailable.as_str().into()),
        ("position", Data::Integer(0)),
        ("duration", Data::Integer(0)),
        ("sample_rate", Data::Integer(0)),
        ("commands", Data::map(std::iter::empty::<(&str, Data)>())),
        ("code", code.code().into()),
    ]);
    Reply {
        owner: owner.into(),
        generation,
        data: Data::map([("desktop", Data::map([("transport", payload)]))]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Probe(mpsc::Sender<thread::ThreadId>);

    impl PlaybackControl for Probe {
        fn pause(&self) -> Result<(), Error> {
            unreachable!()
        }

        fn resume(&self) -> Result<(), Error> {
            unreachable!()
        }

        fn seek(&self, _: u64) -> Result<(), Error> {
            unreachable!()
        }

        fn cancel(&self) {
            let _ = self.0.send(thread::current().id());
        }
    }

    #[test]
    fn cancellation_runs_once_off_the_caller_even_during_activation() {
        for early in [false, true] {
            let live = LiveTransport::new("op".into(), "browser".into(), 1, Arc::new(|_| {}));
            let (tx, rx) = mpsc::channel();
            if early {
                live.cancel_backend();
            }
            live.activate(Arc::new(Probe(tx)));
            live.cancel_backend();
            live.cancel_backend();
            drop(live);
            let timeout = std::time::Duration::from_secs(3);
            let Ok(worker) = rx.recv_timeout(timeout) else {
                panic!("missing cancellation")
            };
            assert_ne!(worker, thread::current().id());
            assert_eq!(
                rx.recv_timeout(timeout),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
        }
    }
}
