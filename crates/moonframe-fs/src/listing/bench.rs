//! Kept independent of the new projection API so the identical workload runs
//! against the original listing and viewport implementations too.
#![allow(clippy::unwrap_used)]
use {
    super::{Cache, Options},
    crate::{dir::scan, viewport::Viewport},
    moonframe_core::Data,
    serde_json::json,
    std::{hint::black_box, time::Instant},
};

#[test]
#[ignore = "release timing: just atlasbench"]
fn atlasbench_demand() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    for i in 0..512 {
        std::fs::write(path.join(format!("item-{i}.jpg")), []).unwrap();
    }
    let mut cache = Cache::default();
    cache.store(path.into(), Ok(scan(path, || false).unwrap()));
    let dir = cache.view(path, &Options::default()).unwrap();
    let revision = dir.get("revision").and_then(Data::as_i64).unwrap();
    let Some(Data::VirtualList(rows)) = dir.get("entries") else {
        panic!("missing rows")
    };
    // No engine configured: stop after building the visible source paths.
    // The control is the real list's materialization of the same rows.
    let mut viewport = Viewport::default();
    for n in [24, 192] {
        let requests: Vec<_> = (0..64)
            .map(|i| {
                let start = i * 5;
                json!({"first":start+1,"last":start+n,"size":128,"revision":revision})
            })
            .collect();
        for control in [false, true] {
            let mut samples = Vec::new();
            for round in 0..33 {
                for (i, request) in requests.iter().enumerate() {
                    let start = Instant::now();
                    if control {
                        for index in i * 5..i * 5 + n {
                            black_box(rows.get(index).unwrap());
                        }
                    } else {
                        black_box(viewport.request(black_box(request), &dir, &cache));
                    }
                    if round != 0 {
                        samples.push(start.elapsed().as_nanos())
                    }
                }
            }
            samples.sort_unstable();
            let label = if control {
                "rows"
            } else {
                "demand"
            };
            eprintln!(
                "atlasbench {label} n={n} samples={} p50_ns={} p95_ns={} p99_ns={}",
                samples.len(),
                samples[samples.len() / 2],
                samples[samples.len() * 95 / 100],
                samples[samples.len() * 99 / 100]
            );
        }
    }
}

/// Time metadata completion and partial-list copies in a WAV-heavy folder.
/// Run with the desktop feature in release mode. File creation is untimed.
#[test]
#[ignore = "release timing: WAV-heavy directory scan"]
fn wav_scan_bench() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path();
    const FILES: usize = 2048;
    for i in 0..FILES {
        std::fs::write(path.join(format!("track-{i}.wav")), b"RIFF").unwrap();
    }
    let mut samples = Vec::new();
    for round in 0..22 {
        let start = Instant::now();
        let entries = black_box(scan(path, || false).unwrap());
        assert_eq!(entries.len(), FILES);
        drop(entries);
        if round >= 2 {
            samples.push(start.elapsed().as_nanos());
        }
    }
    eprintln!("wav_scan files={FILES} samples_ns={samples:?}");
}
