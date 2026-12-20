//! CPU only. No presentation, filesystem, audio, or real owner latency.
#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::*,
    std::{hint::black_box, sync::Arc, time::Instant},
};

fn measure<T>(name: &str, mut work: impl FnMut() -> T) {
    let mut samples = Vec::with_capacity(1000);
    for _ in 0..1000 {
        let start = Instant::now();
        black_box(work());
        samples.push(start.elapsed());
    }
    let first = samples[0];
    samples.sort_unstable();
    let percentile = |p: usize| samples[(samples.len() - 1) * p / 100];
    println!(
        "{name}: first {first:?}, p50 {:?}, p95 {:?}, p99 {:?}, >8.33 ms {}",
        percentile(50),
        percentile(95),
        percentile(99),
        samples.iter().filter(|t| t.as_micros() > 8333).count()
    );
}

struct Owner(Arc<BytesSource>);
impl ShelfOwner for Owner {
    fn resolve(&self, staged: &ObjectRef) -> Result<Resolution, Error> {
        Ok(Resolution::Ready(ResolvedObject {
            object: staged.clone(),
            description: Description::wav("Pacific"),
            source: self.0.clone(),
        }))
    }
}

#[test]
#[ignore = "CPU benchmark, run with --release -- --ignored --nocapture"]
fn search_cpu() {
    let rows: Vec<_> = (0..MAX_SEARCH_ENTRIES)
        .map(|id| SearchEntry {
            id,
            kind: SearchKind::Application,
            label: format!("Pacific Studio {id}"),
            source: "Meridian".into(),
        })
        .collect();
    measure("1024 projected, top 16", || {
        search_projection(black_box(&rows), "studio", 16).unwrap()
    });

    let mut runtime = DesktopRuntime::new(AppPolicy::trusted_children());
    runtime
        .register_owner(
            HostId::new("studio").unwrap(),
            ProviderId::new("audio").unwrap(),
            Arc::new(Owner(Arc::new(
                BytesSource::wav("Pacific", vec![0]).unwrap(),
            ))),
        )
        .unwrap();
    let mut search = DesktopSearch::new(&runtime);
    for _ in 0..MAX_SHELF_ITEMS {
        let object = ObjectRef::wav("studio", "audio", "1").unwrap();
        let item = runtime
            .shelf()
            .stage(object, Description::wav("Pacific"), None)
            .unwrap();
        search.add_object(&runtime, &item).unwrap();
    }
    measure("256 staged, resolve top 16", || {
        search.query(&runtime, "pac", 16).unwrap()
    });
    let shown = search.query(&runtime, "pac", 16).unwrap();
    assert_eq!(shown.len(), 16);
    measure("recheck one staged result", || {
        search.recheck(&runtime, black_box(&shown[0])).unwrap()
    });
}
