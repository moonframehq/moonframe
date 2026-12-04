//! How long the provider's tick takes on a large library: taking in one
//! `sync/maindata` delta, then building and serializing what it publishes
//! (`published`, which `publish` compares with the last). Ignored: it only
//! measures. Each size runs 30 ticks after a warm-up; it prints the median
//! and the slowest, in milliseconds, as one JSON line per size.
//!
//! ```sh
//! cargo test --release -p moonframe-torrent bench -- --ignored --nocapture
//! ```
//!
//! The provider runs on its own thread, not the window's: this is its own
//! CPU per tick (one a second), not a frame's.

use {
    crate::Provider,
    serde_json::{Map, Value, json},
    std::time::{Duration, Instant},
};

/// One torrent as qBittorrent's `sync/maindata` sends it.
fn torrent(index: usize, tick: usize) -> Value {
    let states = [
        "uploading",
        "stalledUP",
        "downloading",
        "stoppedUP",
        "queuedDL",
    ];
    let state = states[index % states.len()];
    let category = ["tv", "movies", "linux", ""][index % 4];
    json!({
        "name": format!("Some.Show.S{:02}E{:02}.1080p.WEB-DL.mkv", index % 30, index % 24),
        "size": 1_000_000_000 + index * 7_919,
        "progress": if index % 5 == 2 { 0.5 } else { 1.0 },
        "state": state,
        "dlspeed": if index % 5 == 2 { 2_000_000 + tick } else { 0 },
        "upspeed": (index * 31 + tick) % 500_000,
        "num_seeds": index % 40,
        "num_complete": index % 400,
        "num_leechs": index % 7,
        "num_incomplete": index % 70,
        "ratio": (index % 300) as f64 / 100.0,
        "eta": 8_640_000,
        "category": category,
        "tags": if index.is_multiple_of(3) { "keep" } else { "" },
        "tracker": format!("https://tracker{}.example/announce/0123456789abcdef", index % 6),
        "private": index.is_multiple_of(2),
        "added_on": 1_700_000_000 + index,
        "seeding_time": index * 3_600,
        "has_tracker_error": false,
        "has_other_announce_error": false,
    })
}

/// A full answer with `count` torrents.
fn full(count: usize) -> Value {
    let torrents: Map<String, Value> = (0..count)
        .map(|index| (format!("{index:040x}"), torrent(index, 0)))
        .collect();
    json!({
        "rid": 1,
        "full_update": true,
        "torrents": torrents,
        "categories": { "tv": { "name": "tv" }, "movies": { "name": "movies" }, "linux": { "name": "linux" } },
        "tags": ["keep"],
        "server_state": { "dl_info_speed": 0, "up_info_speed": 0, "dht_nodes": 300, "connection_status": "connected" },
    })
}

/// A delta as qBittorrent sends one a second: the speeds of the torrents
/// moving, here one in ten.
fn delta(count: usize, tick: usize) -> Value {
    let torrents: Map<String, Value> = (0..count)
        .filter(|index| index % 10 == tick % 10)
        .map(|index| {
            (
                format!("{index:040x}"),
                json!({ "upspeed": (index * 31 + tick) % 500_000, "dlspeed": tick }),
            )
        })
        .collect();
    json!({ "rid": tick + 2, "torrents": torrents, "server_state": { "up_info_speed": tick } })
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[test]
#[ignore = "measures the provider's tick; run it with --release --nocapture"]
fn bench() {
    for count in [100, 1_000, 5_000] {
        let mut provider = Provider::default();
        provider.data.apply(&full(count));
        let _ = provider.published().to_string();
        let mut ticks = Vec::new();
        for tick in 0..30 {
            let answer = delta(count, tick);
            let started = Instant::now();
            provider.data.apply(&answer);
            let line = provider.published().to_string();
            ticks.push(started.elapsed());
            assert!(line.len() > count, "{count} rows published");
        }
        ticks.sort();
        println!(
            "{}",
            json!({
                "torrents": count,
                "median_ms": format!("{:.2}", millis(ticks[ticks.len() / 2])),
                "max_ms": format!("{:.2}", millis(ticks[ticks.len() - 1])),
            })
        );
    }
}
