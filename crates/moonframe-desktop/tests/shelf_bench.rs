//! Run with cargo test --release -p moonframe-desktop --test shelf_bench -- --ignored --nocapture.
//! CPU work only. No audio, GPU or presentation timestamps.
#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::{
        AdmittedInput, AppDescriptor, AppDirectory, AppId, AppIdentity, AppPolicy, BytesSource,
        Choice, CommandHandler, CommandId, CommandSpec, Description, DesktopClient, Error,
        ExportRegistry, HostId, Invocation, Kind, MAX_BYTES, ObjectRef, ProviderId, Registry,
        Reporter, RequestId, Resolution, ResolvedObject, Shelf, ShelfOwner, State,
    },
    std::{
        collections::BTreeMap,
        hint::black_box,
        sync::Arc,
        time::{Duration, Instant},
    },
};

const SILENT_WAV: &[u8] = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x02\0\0\0\x80\x80";

struct BenchSink;
impl CommandHandler for BenchSink {
    fn start(&self, input: AdmittedInput, op: Reporter) -> Result<(), Error> {
        black_box(input.open()?);
        assert!(op.running());
        assert!(op.complete());
        Ok(())
    }
}

struct BenchOwner(Arc<BytesSource>);
impl ShelfOwner for BenchOwner {
    fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
        Ok(Resolution::Ready(ResolvedObject {
            object: staged.clone(),
            description: Description::wav("Pacific.wav"),
            source: self.0.clone(),
        }))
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
#[ignore = "release timing of app discovery/choice, 256-item shelf list, resolve+offer+invoke and foreign export"]
fn shelf_and_discovery_hot_paths() {
    let registry = Registry::new();
    let directory = AppDirectory::new(registry.clone(), AppPolicy::trusted_children());
    let play_cmd = CommandId::new("audio.play-object").unwrap();

    let mut leases = Vec::new();
    for i in 0..8 {
        let mut handlers: BTreeMap<CommandId, Arc<dyn CommandHandler>> = BTreeMap::new();
        handlers.insert(play_cmd.clone(), Arc::new(BenchSink));
        leases.push(
            directory
                .register(
                    &format!("player-{i}"),
                    AppIdentity::TrustedChild,
                    AppDescriptor {
                        app: AppId::new(format!("player.{i}")).unwrap(),
                        title: format!("Player {i}"),
                        commands: vec![CommandSpec::play_wav()],
                    },
                    handlers,
                )
                .unwrap(),
        );
    }

    let shelf = Shelf::new();
    let source = Arc::new(BytesSource::wav("Pacific.wav", SILENT_WAV.to_vec()).unwrap());
    let owner_lease = shelf
        .register_owner(
            HostId::new("cabinet").unwrap(),
            ProviderId::new("fs").unwrap(),
            Arc::new(BenchOwner(source)),
        )
        .unwrap();

    let mut staged_ids = Vec::with_capacity(256);
    for rev in 1..=256 {
        let item = owner_lease
            .stage(
                ObjectRef::wav("cabinet", "fs", &rev.to_string()).unwrap(),
                Description::wav(format!("Track-{rev}.wav")),
                None,
            )
            .unwrap();
        staged_ids.push(item.id);
    }

    let exports = ExportRegistry::standard();
    let audio = Kind::audio();
    let mut choose_times = Vec::with_capacity(500);
    let mut list_times = Vec::with_capacity(500);
    let mut handoff_times = Vec::with_capacity(500);
    let mut export_times = Vec::with_capacity(500);

    for i in 0..500 {
        let start = Instant::now();
        let Choice::Ambiguous(candidates) =
            directory.choose(&audio, "audio/wav", &play_cmd).unwrap()
        else {
            panic!("expected 8 eligible players");
        };
        choose_times.push(start.elapsed());

        let start = Instant::now();
        let page = shelf.list(None, 256).unwrap();
        black_box(page.items.len());
        list_times.push(start.elapsed());

        let item_id = &staged_ids[i % staged_ids.len()];
        let client = registry.client();
        let start = Instant::now();
        let resolved = shelf.resolve(item_id).unwrap();
        let _grant = directory
            .offer_to(
                &client,
                &candidates[0].offer.target,
                resolved.object.clone(),
                resolved.source,
            )
            .unwrap();
        let op = client
            .invoke(Invocation {
                request: RequestId::random(),
                target: candidates[0].offer.target.clone(),
                object: Some(resolved.object),
            })
            .unwrap();
        assert_eq!(client.status(op).unwrap().state, State::Completed);
        handoff_times.push(start.elapsed());

        let start = Instant::now();
        let payload = exports
            .export_from_shelf(&shelf, item_id, "audio/wav", MAX_BYTES)
            .unwrap();
        black_box(payload.bytes.len());
        export_times.push(start.elapsed());
    }

    report("choose among 8 players", choose_times);
    report("list 256 shelf items", list_times);
    report("resolve + offer_to + invoke", handoff_times);
    report("foreign export_from_shelf", export_times);
    drop(leases);
    drop(owner_lease);
}
