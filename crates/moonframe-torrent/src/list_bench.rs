//! How long the list takes to build over 10,000 torrents with a condition
//! search, a grouping, and both, after one `sync/maindata` delta each tick,
//! as `bench.rs` measures the plain list. Ignored: it only measures.
//!
//! ```sh
//! cargo test --release -p moonframe-torrent list::bench -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    crate::{
        Provider,
        bench::{delta, full},
    },
    serde_json::json,
    std::time::{Duration, Instant},
};

const COUNT: usize = 10_000;

fn measure(setup: &[serde_json::Value]) -> (Duration, Duration) {
    let mut provider = Provider::default();
    provider.data.apply(&full(COUNT));
    for message in setup {
        let mut message = message.clone();
        if provider.receive_list(&mut message).is_none() {
            provider.receive_json(&message);
        }
    }
    provider.changed().unwrap();
    let mut ticks = Vec::new();
    for tick in 0..30 {
        let answer = delta(COUNT, tick);
        let started = Instant::now();
        provider.data.apply(&answer);
        provider.changed().unwrap();
        ticks.push(started.elapsed());
    }
    ticks.sort();
    (ticks[ticks.len() / 2], ticks[ticks.len() - 1])
}

#[test]
#[ignore = "measures the list with conditions and groups; run it with --release --nocapture"]
fn bench_conditions_and_groups() {
    let search =
        json!({"query": "size:>900mb ratio:<2 -s01 tag:keep tracker:tracker3 private:yes"});
    for (name, setup) in [
        ("plain", vec![]),
        ("conditions", vec![search.clone()]),
        ("sorted by speed", vec![json!({"sort": "down"})]),
        ("words", vec![json!({"query": "show 1080p -s01"})]),
        ("grouped by status", vec![json!({"group": "status"})]),
        ("grouped by tracker", vec![json!({"group": "tracker"})]),
        ("grouped by day", vec![json!({"group": "added"})]),
        ("conditions, grouped, second sort", vec![
            search,
            json!({"group": "category"}),
            json!({"sort": "size", "shift": true}),
        ]),
    ] {
        let (median, max) = measure(&setup);
        println!(
            "{}",
            json!({
                "case": name,
                "torrents": COUNT,
                "median_ms": format!("{:.2}", median.as_secs_f64() * 1000.0),
                "max_ms": format!("{:.2}", max.as_secs_f64() * 1000.0),
            })
        );
    }
}
