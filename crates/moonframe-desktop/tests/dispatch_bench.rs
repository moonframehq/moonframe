//! Run with cargo test --release -p moonframe-desktop --test dispatch_bench -- --ignored --nocapture.
//! CPU work only. No audio, GPU or presentation timestamps.
#![allow(clippy::unwrap_used)]
use {
    moonframe_core::{Data, ListSource, SharedList},
    moonframe_desktop::{
        AdmittedInput, BytesSource, CommandHandler, CommandSpec, DesktopClient, Error, Invocation,
        ObjectRef, Registry, Reporter, RequestId, State,
    },
    std::{
        hint::black_box,
        sync::Arc,
        time::{Duration, Instant},
    },
};

struct Sink;
impl CommandHandler for Sink {
    fn start(&self, input: AdmittedInput, op: Reporter) -> Result<(), Error> {
        black_box(input.open()?);
        assert!(op.running());
        assert!(op.complete());
        Ok(())
    }
}

#[derive(Debug)]
struct Rows(u64);
impl ListSource for Rows {
    fn len(&self) -> usize {
        10_000
    }

    fn revision(&self) -> u64 {
        self.0
    }

    fn get(&self, index: usize) -> Option<Data> {
        (index < self.len()).then(|| Data::Integer(((index as u64 + self.0) % 10_000) as i64))
    }
}

fn report(name: &str, mut times: Vec<Duration>) {
    let first = times[0];
    times.sort_unstable();
    let percentile = |p| times[(times.len() - 1) * p / 100usize];
    let over = times.iter().filter(|t| t.as_micros() > 8333).count();
    println!(
        "{name} first {first:?} p50 {:?} p95 {:?} p99 {:?} over 8.33 ms {over}",
        percentile(50),
        percentile(95),
        percentile(99)
    );
}

#[test]
#[ignore = "release timing of dispatch, 16 subscriptions and a virtual listing"]
fn closed_palette_dispatch() {
    let registry = Registry::new();
    let player = registry
        .register("player", CommandSpec::play_wav(), Arc::new(Sink))
        .unwrap();
    let mut calls = vec![];
    let mut subscribers = vec![];
    let mut updates = vec![];
    for revision in 1..=500 {
        let client = registry.client();
        let source = BytesSource::wav("sample.wav", vec![0; 128]).unwrap();
        let object = ObjectRef::wav("cabinet", "fs", &revision.to_string()).unwrap();
        let _grant = registry
            .offer(&client, &player, object.clone(), Arc::new(source))
            .unwrap();
        let start = Instant::now();
        let target = client.discover(&object).unwrap().remove(0).target;
        let op = client
            .invoke(Invocation {
                request: RequestId::random(),
                target,
                object: Some(object),
            })
            .unwrap();
        calls.push(start.elapsed());
        let start = Instant::now();
        for _ in 0..16 {
            let mut subscription = client.watch(op, 0).unwrap();
            assert_eq!(subscription.recv().unwrap().state, State::Completed);
        }
        subscribers.push(start.elapsed());
        let start = Instant::now();
        let rows = SharedList::new(Arc::new(Rows(revision)));
        for i in 5000..5062 {
            black_box(rows.get(i).unwrap());
        }
        updates.push(start.elapsed());
    }
    report("discover and invoke", calls);
    report("16 late subscriptions", subscribers);
    report("one 62-row viewport of 10,000", updates);
}

#[test]
#[ignore = "release timing of connected transport fan-out and hidden views"]
fn transport_fanout_and_hidden_views() {
    use moonframe_desktop::{
        ComponentRegistry, ComponentSpec, MountBinding, OperationId, PLAYER_TRANSPORT_VERSION,
        TransportCommand, TransportCommandKind, TransportController, TransportSnapshot,
        TransportState,
    };

    struct BenchPlayer(std::sync::Mutex<TransportSnapshot>);
    impl TransportController for BenchPlayer {
        fn snapshot(&self) -> TransportSnapshot {
            self.0.lock().unwrap().clone()
        }

        fn control(&self, cmd: TransportCommand) -> Result<TransportSnapshot, Error> {
            let mut s = self.0.lock().unwrap();
            match cmd {
                TransportCommand::Pause => s.state = TransportState::Paused,
                TransportCommand::Resume => s.state = TransportState::Playing,
                TransportCommand::Seek { frame } => s.position_frames = frame.min(s.total_frames),
                TransportCommand::Stop => s.state = TransportState::Cancelled,
            }
            Ok(s.clone())
        }
    }

    let registry = ComponentRegistry::new();
    let op = OperationId::random();
    let initial = TransportSnapshot::initial(
        op,
        PLAYER_TRANSPORT_VERSION,
        TransportState::Playing,
        0,
        480_000,
        48_000,
    );
    let controller = Arc::new(BenchPlayer(std::sync::Mutex::new(initial.clone())));
    let export = registry
        .export("player", ComponentSpec::player_transport(), op, controller)
        .unwrap();

    let all = [
        TransportCommandKind::Pause,
        TransportCommandKind::Resume,
        TransportCommandKind::Seek,
        TransportCommandKind::Stop,
    ];
    let mut visible_mounts = Vec::new();
    let mut visible_subs = Vec::new();
    for i in 0..16 {
        let mount = registry
            .mount(
                &export,
                MountBinding::controlled(&format!("view.{i}"), all).unwrap(),
            )
            .unwrap();
        let mut sub = mount.subscribe(0).unwrap();
        sub.recv().unwrap();
        visible_mounts.push(mount);
        visible_subs.push(sub);
    }

    let mut hidden_mounts = Vec::new();
    let mut hidden_subs = Vec::new();
    for i in 0..16 {
        let mount = registry
            .mount(
                &export,
                MountBinding::read_only(&format!("hidden.{i}"))
                    .unwrap()
                    .with_visible(false),
            )
            .unwrap();
        let sub = mount.subscribe(0).unwrap();
        hidden_mounts.push(mount);
        hidden_subs.push(sub);
    }

    let mut fanout_times = Vec::with_capacity(500);
    let mut hidden_wakeups = 0usize;
    for step in 1..=500u64 {
        let start = Instant::now();
        let mut snap = initial.clone();
        snap.position_frames = step * 480;
        let published = export.publish(snap).unwrap();
        for sub in &mut visible_subs {
            assert_eq!(sub.try_recv().unwrap(), Some(published.clone()));
        }
        fanout_times.push(start.elapsed());
        for sub in &mut hidden_subs {
            if sub.try_recv().unwrap().is_some() {
                hidden_wakeups += 1;
            }
        }
    }
    assert_eq!(hidden_wakeups, 0);
    report("16 visible transport fan-out", fanout_times);
    drop(visible_mounts);
    drop(hidden_mounts);
}
