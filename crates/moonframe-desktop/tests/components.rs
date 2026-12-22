#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::{
        ComponentId, ComponentRegistry, ComponentSpec, Error, MountBinding, OperationId,
        PLAYER_TRANSPORT_VERSION, SizeConstraints, StateSchema, TransportCommand,
        TransportCommandKind, TransportController, TransportSnapshot, TransportState,
    },
    std::{
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    },
};

struct FakePlayer {
    state: Mutex<TransportSnapshot>,
    commands: AtomicUsize,
    starts: AtomicUsize,
}

impl FakePlayer {
    fn new(op: OperationId, total_frames: u64, sample_rate: u32) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(TransportSnapshot::initial(
                op,
                PLAYER_TRANSPORT_VERSION,
                TransportState::Playing,
                0,
                total_frames,
                sample_rate,
            )),
            commands: AtomicUsize::new(0),
            starts: AtomicUsize::new(1),
        })
    }

    fn advance(&self, frame: u64) -> TransportSnapshot {
        let mut state = self.state.lock().unwrap();
        state.position_frames = frame.min(state.total_frames);
        state.clone()
    }
}

impl TransportController for FakePlayer {
    fn snapshot(&self) -> TransportSnapshot {
        self.state.lock().unwrap().clone()
    }

    fn control(&self, command: TransportCommand) -> Result<TransportSnapshot, Error> {
        self.commands.fetch_add(1, Ordering::SeqCst);
        let mut state = self.state.lock().unwrap();
        if state.state.is_terminal() {
            return Err(Error::Stale);
        }
        match command {
            TransportCommand::Pause => {
                state.state = TransportState::Paused;
            },
            TransportCommand::Resume => {
                if state.state != TransportState::Playing {
                    state.state = TransportState::Playing;
                    self.starts.fetch_add(1, Ordering::SeqCst);
                }
            },
            TransportCommand::Seek { frame } => {
                state.position_frames = frame.min(state.total_frames);
            },
            TransportCommand::Stop => {
                state.state = TransportState::Cancelled;
            },
        }
        Ok(state.clone())
    }
}

fn fresh_op() -> OperationId {
    serde_json::from_str(&format!("\"{}\"", uuid::Uuid::new_v4())).unwrap()
}

#[test]
fn two_views_share_one_stream_for_pause_seek_and_resume() {
    let registry = ComponentRegistry::new();
    let op = fresh_op();
    let player = FakePlayer::new(op, 144_000, 48_000);
    let export = registry
        .export(
            "player",
            ComponentSpec::player_transport(),
            op,
            player.clone(),
        )
        .unwrap();

    let all = [
        TransportCommandKind::Pause,
        TransportCommandKind::Resume,
        TransportCommandKind::Seek,
        TransportCommandKind::Stop,
    ];
    let cabinet = registry
        .mount(
            &export,
            MountBinding::controlled("cabinet.browser", all).unwrap(),
        )
        .unwrap();
    let detached = registry
        .mount(
            &export,
            MountBinding::controlled("player.transport", all).unwrap(),
        )
        .unwrap();

    let mut sub_cabinet = cabinet.subscribe(0).unwrap();
    let mut sub_detached = detached.subscribe(0).unwrap();

    // Both views receive the initial playing snapshot.
    let s1 = sub_cabinet.recv().unwrap();
    let s2 = sub_detached.recv().unwrap();
    assert_eq!(s1, s2);
    assert_eq!(s1.state, TransportState::Playing);
    assert_eq!(s1.position_frames, 0);

    // Pause from detached view.
    export.publish(player.advance(24_000));
    let paused = detached.send(TransportCommand::Pause).unwrap();
    assert_eq!(paused.state, TransportState::Paused);
    assert_eq!(paused.position_frames, 24_000);

    // Both views coalesce to the paused state at the exact same position.
    assert_eq!(sub_cabinet.recv().unwrap(), paused);
    assert_eq!(sub_detached.recv().unwrap(), paused);

    // Seek from Cabinet while paused stays paused and updates both views.
    let sought = cabinet
        .send(TransportCommand::Seek { frame: 72_000 })
        .unwrap();
    assert_eq!(sought.state, TransportState::Paused);
    assert_eq!(sought.position_frames, 72_000);
    assert_eq!(sought.progress_permille(), 500);
    assert_eq!(player.starts.load(Ordering::SeqCst), 1);

    assert_eq!(sub_cabinet.recv().unwrap(), sought);
    assert_eq!(sub_detached.recv().unwrap(), sought);

    // Resume from detached view resumes from 72_000.
    let resumed = detached.send(TransportCommand::Resume).unwrap();
    assert_eq!(resumed.state, TransportState::Playing);
    assert_eq!(resumed.position_frames, 72_000);
    assert_eq!(sub_cabinet.recv().unwrap(), resumed);
    assert_eq!(sub_detached.recv().unwrap(), resumed);
}

#[test]
fn read_only_mount_cannot_control_and_hidden_view_gets_zero_wakeups() {
    let registry = ComponentRegistry::new();
    let op = fresh_op();
    let player = FakePlayer::new(op, 96_000, 48_000);
    let export = registry
        .export(
            "player",
            ComponentSpec::player_transport(),
            op,
            player.clone(),
        )
        .unwrap();

    let readonly = registry
        .mount(&export, MountBinding::read_only("cabinet.inline").unwrap())
        .unwrap();
    let mut sub = readonly.subscribe(0).unwrap();
    assert_eq!(sub.recv().unwrap().position_frames, 0);

    // Read-only view cannot pause, seek or stop.
    assert_eq!(readonly.send(TransportCommand::Pause), Err(Error::Denied));
    assert_eq!(
        readonly.send(TransportCommand::Seek { frame: 100 }),
        Err(Error::Denied)
    );
    assert_eq!(readonly.send(TransportCommand::Stop), Err(Error::Denied));
    assert_eq!(player.commands.load(Ordering::SeqCst), 0);

    // Hide the view: multiple updates produce zero deliveries or wakeups.
    readonly.set_visible(false);
    export.publish(player.advance(10_000));
    export.publish(player.advance(20_000));
    export.publish(player.advance(30_000));
    assert_eq!(sub.try_recv().unwrap(), None);
    assert_eq!(sub.recv_timeout(Duration::from_millis(25)).unwrap(), None);

    // Show the view again: receives ONE coalesced latest snapshot.
    readonly.set_visible(true);
    let latest = sub
        .recv_timeout(Duration::from_millis(50))
        .unwrap()
        .unwrap();
    assert_eq!(latest.position_frames, 30_000);
    assert_eq!(sub.try_recv().unwrap(), None);
}

#[test]
fn close_revoke_disconnect_and_reconnect_require_renewed_authority_without_replay() {
    let registry = ComponentRegistry::new();
    let op = fresh_op();
    let player = FakePlayer::new(op, 48_000, 48_000);
    let export = registry
        .export(
            "player",
            ComponentSpec::player_transport(),
            op,
            player.clone(),
        )
        .unwrap();

    let all = [
        TransportCommandKind::Pause,
        TransportCommandKind::Resume,
        TransportCommandKind::Seek,
        TransportCommandKind::Stop,
    ];
    let primary = registry
        .mount(
            &export,
            MountBinding::controlled("cabinet.browser", all).unwrap(),
        )
        .unwrap();
    let detached = registry
        .mount(
            &export,
            MountBinding::controlled("player.transport", all).unwrap(),
        )
        .unwrap();
    let extra = registry
        .mount(
            &export,
            MountBinding::controlled("player.extra", all).unwrap(),
        )
        .unwrap();

    let mut sub_primary = primary.subscribe(0).unwrap();
    let mut sub_detached = detached.subscribe(0).unwrap();
    let mut sub_extra = extra.subscribe(0).unwrap();
    sub_primary.recv().unwrap();
    sub_detached.recv().unwrap();
    sub_extra.recv().unwrap();

    // Closing detached drops its subscription without interrupting playback.
    detached.unmount();
    assert_eq!(sub_detached.try_recv(), Err(Error::Unavailable));
    assert_eq!(registry.active_mount_count(&export), 2);
    assert_eq!(primary.snapshot().unwrap().state, TransportState::Playing);

    // Revoking one mount affects only that mount.
    assert!(registry.revoke_mount(extra.id()));
    assert_eq!(sub_extra.try_recv(), Err(Error::Unavailable));
    assert_eq!(extra.send(TransportCommand::Pause), Err(Error::Unavailable));
    assert_eq!(
        primary.send(TransportCommand::Pause).unwrap().state,
        TransportState::Paused
    );
    assert_eq!(sub_primary.recv().unwrap().state, TransportState::Paused);

    // Disconnect (owner lost) notifies visible mounts with Unknown, no replay.
    export.disconnect();
    let lost = sub_primary.recv().unwrap();
    assert_eq!(lost.state, TransportState::Unknown);
    assert_eq!(sub_primary.try_recv(), Err(Error::Unavailable));
    assert_eq!(
        primary.send(TransportCommand::Resume),
        Err(Error::Unavailable)
    );
    assert_eq!(player.starts.load(Ordering::SeqCst), 1);

    // Player restarts with a new export (paused): old mount stays dead, new mount succeeds without auto-play.
    let op2 = fresh_op();
    let restarted = FakePlayer::new(op2, 48_000, 48_000);
    restarted.control(TransportCommand::Pause).unwrap();
    let export2 = registry
        .export(
            "player",
            ComponentSpec::player_transport(),
            op2,
            restarted.clone(),
        )
        .unwrap();
    assert_eq!(
        primary.send(TransportCommand::Resume),
        Err(Error::Unavailable)
    );

    let reconnected = registry
        .mount(
            &export2,
            MountBinding::controlled("cabinet.browser", all).unwrap(),
        )
        .unwrap();
    assert_eq!(
        reconnected.snapshot().unwrap().state,
        TransportState::Paused
    );
    assert_eq!(restarted.starts.load(Ordering::SeqCst), 1);
}

#[test]
fn unknown_version_renders_safe_unavailable_view_and_rejects_spec_errors() {
    let registry = ComponentRegistry::new();
    let op = fresh_op();
    let player = FakePlayer::new(op, 48_000, 48_000);

    // Reject invalid descriptors.
    let mut bad_size = ComponentSpec::player_transport();
    bad_size.size = SizeConstraints {
        min_width: 400,
        min_height: 120,
        default_width: 300,
        default_height: 120,
        max_width: None,
        max_height: None,
    };
    assert_eq!(
        registry
            .export("player", bad_size, op, player.clone())
            .err(),
        Some(Error::Invalid)
    );

    let mut bad_schema = ComponentSpec::player_transport();
    bad_schema.state_schema = StateSchema {
        name: "player.transport".into(),
        version: 1,
        fields: vec!["state".into(), "state".into()],
    };
    assert_eq!(
        registry
            .export("player", bad_schema, op, player.clone())
            .err(),
        Some(Error::Invalid)
    );

    // Export future version 2 and mount with a v1-only viewer.
    let mut v2 = ComponentSpec::player_transport();
    v2.id = ComponentId::new("player.transport").unwrap();
    v2.version = 2;
    let export = registry.export("player", v2, op, player.clone()).unwrap();

    // Duplicate active export for same owner/component/op is rejected.
    let mut v2_dup = ComponentSpec::player_transport();
    v2_dup.version = 2;
    assert_eq!(
        registry.export("player", v2_dup, op, player.clone()).err(),
        Some(Error::Conflict)
    );

    let mount = registry
        .mount(
            &export,
            MountBinding::controlled("cabinet.browser", [TransportCommandKind::Pause])
                .unwrap()
                .with_versions(1..=1),
        )
        .unwrap();
    assert!(!mount.is_compatible());
    assert!(mount.allowed_commands().is_empty());
    let snap = mount.snapshot().unwrap();
    assert_eq!(snap.state, TransportState::Unavailable);
    assert_eq!(snap.code, Some(Error::Unsupported));
    assert_eq!(mount.send(TransportCommand::Pause), Err(Error::Unsupported));

    let mut sub = mount.subscribe(0).unwrap();
    let delivered = sub.recv().unwrap();
    assert_eq!(delivered.state, TransportState::Unavailable);
    assert_eq!(delivered.code, Some(Error::Unsupported));
}

#[test]
fn a_late_control_reply_cannot_replace_newer_progress_or_another_operation() {
    struct Delayed {
        initial: TransportSnapshot,
        during_command: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        calls: AtomicUsize,
    }
    impl TransportController for Delayed {
        fn snapshot(&self) -> TransportSnapshot {
            self.initial.clone()
        }

        fn control(&self, _: TransportCommand) -> Result<TransportSnapshot, Error> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            let mut late = self.snapshot();
            if let Some(callback) = self.during_command.lock().unwrap().take() {
                callback();
            } else {
                late.op = fresh_op();
            }
            late.state = TransportState::Paused;
            Ok(late)
        }
    }

    let registry = ComponentRegistry::new();
    let op = fresh_op();
    let controller = Arc::new(Delayed {
        initial: FakePlayer::new(op, 144_000, 48_000).snapshot(),
        during_command: Mutex::new(None),
        calls: AtomicUsize::new(0),
    });
    let export = Arc::new(
        registry
            .export(
                "player",
                ComponentSpec::player_transport(),
                op,
                controller.clone(),
            )
            .unwrap(),
    );
    let mounted = registry
        .mount(
            &export,
            MountBinding::controlled("cabinet", [TransportCommandKind::Pause]).unwrap(),
        )
        .unwrap();
    let mut foreign = export.snapshot();
    foreign.op = fresh_op();
    foreign.state = TransportState::Paused;
    assert!(export.publish(foreign).is_none());
    let publisher = export.clone();
    *controller.during_command.lock().unwrap() = Some(Box::new(move || {
        let mut tick = publisher.snapshot();
        tick.position_frames = 24_000;
        publisher.publish(tick).unwrap();
    }));
    let latest = mounted.send(TransportCommand::Pause).unwrap();
    assert_eq!(latest.position_frames, 24_000);
    assert_eq!(latest.state, TransportState::Playing);
    assert_eq!(mounted.send(TransportCommand::Pause), Err(Error::Invalid));
    assert_eq!(export.snapshot(), latest);
    let mut done = latest;
    done.state = TransportState::Completed;
    export.publish(done).unwrap();
    assert_eq!(
        mounted.send(TransportCommand::Pause),
        Err(Error::Unavailable)
    );
    assert_eq!(controller.calls.load(Ordering::Relaxed), 2);
}

#[test]
fn wrong_op_and_stale_seek_or_terminal_ordering_never_regress_state() {
    struct OrderingController {
        initial: TransportSnapshot,
        on_control: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        calls: AtomicUsize,
    }
    impl TransportController for OrderingController {
        fn snapshot(&self) -> TransportSnapshot {
            self.initial.clone()
        }

        fn control(&self, command: TransportCommand) -> Result<TransportSnapshot, Error> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(cb) = self.on_control.lock().unwrap().take() {
                cb();
            }
            let mut next = self.initial.clone();
            match command {
                TransportCommand::Seek { frame } => next.position_frames = frame,
                TransportCommand::Pause => next.state = TransportState::Paused,
                TransportCommand::Resume => next.state = TransportState::Playing,
                TransportCommand::Stop => next.state = TransportState::Cancelled,
            }
            Ok(next)
        }
    }

    let registry = ComponentRegistry::new();
    let op = fresh_op();
    let other_op = fresh_op();

    // Reject exporting when the controller's initial snapshot belongs to another op.
    let mismatched = FakePlayer::new(other_op, 100_000, 48_000);
    assert_eq!(
        registry
            .export("player", ComponentSpec::player_transport(), op, mismatched)
            .err(),
        Some(Error::Invalid)
    );

    let controller = Arc::new(OrderingController {
        initial: TransportSnapshot::initial(
            op,
            PLAYER_TRANSPORT_VERSION,
            TransportState::Playing,
            0,
            100_000,
            48_000,
        ),
        on_control: Mutex::new(None),
        calls: AtomicUsize::new(0),
    });
    let export = Arc::new(
        registry
            .export(
                "player",
                ComponentSpec::player_transport(),
                op,
                controller.clone(),
            )
            .unwrap(),
    );
    let all = [
        TransportCommandKind::Pause,
        TransportCommandKind::Resume,
        TransportCommandKind::Seek,
        TransportCommandKind::Stop,
    ];
    let mount = registry
        .mount(&export, MountBinding::controlled("cabinet", all).unwrap())
        .unwrap();
    let mut sub = mount.subscribe(0).unwrap();
    let first = sub.recv().unwrap();
    assert_eq!(first.seq, 1);

    // Direct publish with wrong op is rejected and wakes no subscriber.
    let wrong = TransportSnapshot::initial(
        other_op,
        PLAYER_TRANSPORT_VERSION,
        TransportState::Paused,
        5_000,
        100_000,
        48_000,
    );
    assert!(export.publish(wrong).is_none());
    assert_eq!(sub.try_recv().unwrap(), None);
    assert_eq!(export.snapshot(), first);

    // A stale Seek(10_000) finishing after a newer Seek(90_000) cannot overwrite 90_000.
    let pub_export = export.clone();
    *controller.on_control.lock().unwrap() = Some(Box::new(move || {
        let mut newer = pub_export.snapshot();
        newer.position_frames = 90_000;
        pub_export.publish(newer).unwrap();
    }));
    let after_race = mount
        .send(TransportCommand::Seek { frame: 10_000 })
        .unwrap();
    assert_eq!(after_race.position_frames, 90_000);
    assert_eq!(export.snapshot().position_frames, 90_000);
    let observed = sub.recv().unwrap();
    assert_eq!(observed.position_frames, 90_000);
    assert_eq!(sub.try_recv().unwrap(), None);

    // A stale Seek(20_000) finishing after a concurrent Completed terminal state
    // cannot overwrite Completed.
    let pub_export = export.clone();
    *controller.on_control.lock().unwrap() = Some(Box::new(move || {
        let mut done = pub_export.snapshot();
        done.state = TransportState::Completed;
        done.position_frames = done.total_frames;
        pub_export.publish(done).unwrap();
    }));
    let after_done = mount
        .send(TransportCommand::Seek { frame: 20_000 })
        .unwrap();
    assert_eq!(after_done.state, TransportState::Completed);
    assert_eq!(export.snapshot().state, TransportState::Completed);
    let done_snap = sub.recv().unwrap();
    assert_eq!(done_snap.state, TransportState::Completed);
    assert_eq!(sub.try_recv(), Err(Error::Unavailable));
}

#[test]
fn terminal_export_rejects_all_commands_before_touching_controller() {
    for terminal in [
        TransportState::Completed,
        TransportState::Cancelled,
        TransportState::Failed,
    ] {
        let registry = ComponentRegistry::new();
        let op = fresh_op();
        let player = FakePlayer::new(op, 48_000, 48_000);
        let export = registry
            .export(
                "player",
                ComponentSpec::player_transport(),
                op,
                player.clone(),
            )
            .unwrap();
        let all = [
            TransportCommandKind::Pause,
            TransportCommandKind::Resume,
            TransportCommandKind::Seek,
            TransportCommandKind::Stop,
        ];
        let mount = registry
            .mount(&export, MountBinding::controlled("cabinet", all).unwrap())
            .unwrap();

        let mut done = export.snapshot();
        done.state = terminal;
        done.code = (terminal == TransportState::Failed).then_some(Error::DeviceFailed);
        export.publish(done).unwrap();

        // Further publishes are rejected after terminal state.
        let mut replay = export.snapshot();
        replay.state = TransportState::Playing;
        replay.position_frames = 12_000;
        assert!(export.publish(replay).is_none());

        // Every command is rejected before touching the controller.
        let calls_before = player.commands.load(Ordering::SeqCst);
        for cmd in [
            TransportCommand::Pause,
            TransportCommand::Resume,
            TransportCommand::Seek { frame: 100 },
            TransportCommand::Stop,
        ] {
            assert_eq!(mount.send(cmd), Err(Error::Unavailable), "{terminal:?}");
        }
        assert_eq!(player.commands.load(Ordering::SeqCst), calls_before);
    }
}

#[test]
fn revoke_disconnect_and_terminal_unblock_hidden_and_incompatible_subscribers() {
    use std::sync::mpsc;

    enum Trigger {
        RevokeMount,
        Disconnect,
        DropExport,
        TerminalComplete,
    }

    for trigger in [
        Trigger::RevokeMount,
        Trigger::Disconnect,
        Trigger::DropExport,
        Trigger::TerminalComplete,
    ] {
        let registry = ComponentRegistry::new();
        let op = fresh_op();
        let player = FakePlayer::new(op, 48_000, 48_000);

        // Compatible hidden mount.
        let export_v1 = registry
            .export(
                "player",
                ComponentSpec::player_transport(),
                op,
                player.clone(),
            )
            .unwrap();
        let hidden = registry
            .mount(
                &export_v1,
                MountBinding::read_only("hidden.view")
                    .unwrap()
                    .with_visible(false),
            )
            .unwrap();
        let mut hidden_sub = hidden.subscribe(0).unwrap();

        // Incompatible visible (after initial Unavailable) and hidden mounts.
        let op_v2 = fresh_op();
        let player_v2 = FakePlayer::new(op_v2, 48_000, 48_000);
        let mut spec_v2 = ComponentSpec::player_transport();
        spec_v2.version = 2;
        let export_v2 = registry
            .export("player", spec_v2, op_v2, player_v2.clone())
            .unwrap();
        let incompat_vis = registry
            .mount(
                &export_v2,
                MountBinding::read_only("incompat.vis")
                    .unwrap()
                    .with_versions(1..=1),
            )
            .unwrap();
        let mut incompat_vis_sub = incompat_vis.subscribe(0).unwrap();
        assert_eq!(
            incompat_vis_sub.recv().unwrap().code,
            Some(Error::Unsupported)
        );
        let incompat_hid = registry
            .mount(
                &export_v2,
                MountBinding::read_only("incompat.hid")
                    .unwrap()
                    .with_versions(1..=1)
                    .with_visible(false),
            )
            .unwrap();
        let mut incompat_hid_sub = incompat_hid.subscribe(0).unwrap();

        let (tx1, rx1) = mpsc::channel();
        let t1 = std::thread::spawn(move || {
            let _ = tx1.send(hidden_sub.recv());
        });
        let (tx2, rx2) = mpsc::channel();
        let t2 = std::thread::spawn(move || {
            let _ = tx2.send(incompat_vis_sub.recv());
        });
        let (tx3, rx3) = mpsc::channel();
        let t3 = std::thread::spawn(move || {
            let _ = tx3.send(incompat_hid_sub.recv());
        });

        // Give subscriber threads a moment to park in recv().
        std::thread::sleep(Duration::from_millis(15));

        match trigger {
            Trigger::RevokeMount => {
                assert!(registry.revoke_mount(hidden.id()));
                assert!(registry.revoke_mount(incompat_vis.id()));
                assert!(registry.revoke_mount(incompat_hid.id()));
                assert_eq!(incompat_vis.snapshot(), Err(Error::Unavailable));
                assert_eq!(incompat_hid.snapshot(), Err(Error::Unavailable));
            },
            Trigger::Disconnect => {
                export_v1.disconnect();
                export_v2.disconnect();
                assert_eq!(incompat_vis.snapshot(), Err(Error::Unavailable));
            },
            Trigger::DropExport => {
                drop(export_v1);
                drop(export_v2);
                assert_eq!(incompat_vis.snapshot(), Err(Error::Unavailable));
            },
            Trigger::TerminalComplete => {
                let mut done1 = export_v1.snapshot();
                done1.state = TransportState::Completed;
                export_v1.publish(done1).unwrap();
                let mut done2 = export_v2.snapshot();
                done2.state = TransportState::Completed;
                export_v2.publish(done2).unwrap();
            },
        }

        let wait = Duration::from_secs(2);
        assert_eq!(rx1.recv_timeout(wait).unwrap(), Err(Error::Unavailable));
        assert_eq!(rx2.recv_timeout(wait).unwrap(), Err(Error::Unavailable));
        assert_eq!(rx3.recv_timeout(wait).unwrap(), Err(Error::Unavailable));
        t1.join().unwrap();
        t2.join().unwrap();
        t3.join().unwrap();

        // None of these lifecycle transitions may replay or restart playback.
        assert_eq!(player.starts.load(Ordering::SeqCst), 1);
        assert_eq!(player.commands.load(Ordering::SeqCst), 0);
        assert_eq!(player_v2.starts.load(Ordering::SeqCst), 1);
        assert_eq!(player_v2.commands.load(Ordering::SeqCst), 0);
    }
}
