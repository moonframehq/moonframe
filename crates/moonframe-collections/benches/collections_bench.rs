//! Benchmarks `moonframe-collections` SQLite writes, filtered reads, and
//! non-blocking provider dispatch.
//!
//!   cargo bench --locked -p moonframe-collections --bench collections_bench

use {
    moonframe_collections::{
        model::{Put, Query},
        store::Store,
    },
    serde_json::json,
    std::time::{Duration, Instant},
};

fn report(label: &str, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    let at = |q: f64| samples[((samples.len() as f64 * q) as usize).min(samples.len() - 1)];
    println!(
        "{label}: p50={:.1?}  p95={:.1?}  p99={:.1?}",
        at(0.50),
        at(0.95),
        at(0.99),
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let store = Store::open(&dir.path().join("collections.sqlite"))?;

    // Seed 500 records (projects, films, cuts, beats, comments).
    for i in 0..500 {
        let kind = match i % 5 {
            0 => "project",
            1 => "film",
            2 => "cut",
            3 => "beat",
            _ => "comment",
        };
        store
            .put("studio", Put {
                kind: kind.into(),
                id: Some(format!("rec-{i}")),
                parent: (i > 0).then(|| format!("rec-{}", i / 5)),
                title: format!("Item {i} ({kind})"),
                status: Some("open".into()),
                tags: vec!["v1".into()],
                data: json!({ "at": i as f64 * 0.5, "frame": i * 12 }),
            })
            .map_err(|e| format!("seed: {e}"))?;
    }

    let mut writes = Vec::with_capacity(200);
    for i in 0..200 {
        let started = Instant::now();
        store
            .put("studio", Put {
                kind: "comment".into(),
                id: Some(format!("c-{i}")),
                parent: Some("rec-2".into()),
                title: format!("Review note {i}"),
                status: Some("open".into()),
                tags: vec!["director".into()],
                data: json!({ "at": 44.25, "frame": 1062, "note": "Hold 6 frames" }),
            })
            .map_err(|e| format!("put: {e}"))?;
        writes.push(started.elapsed());
    }
    report("collections put (500-700 records, WAL)", writes);

    let mut reads = Vec::with_capacity(500);
    let query = Query {
        kind: Some("beat".into()),
        ..Query::default()
    };
    for _ in 0..500 {
        let started = Instant::now();
        let page = store
            .list("studio", &query)
            .map_err(|e| format!("list: {e}"))?;
        assert!(!page.records.is_empty());
        reads.push(started.elapsed());
    }
    report("collections list filtered by kind (700 records)", reads);

    Ok(())
}
