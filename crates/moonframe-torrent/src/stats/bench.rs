//! What recording costs at 10,000 torrents, a thousand of them uploading
//! every second. The poll's own share (reading what moved) runs on the
//! provider's thread, once a second; taking a sample in, writing a minute
//! and answering the page run on the statistics worker. Then a day of
//! recording, sampled every ten seconds (the same buckets as every second),
//! for the database's size and the page's cost at the end of it.
//!
//! ```sh
//! cargo test --release -p moonframe-torrent stats::bench -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::{
        report::Period,
        sample::Sampler,
        store::{Pending, Store},
        worker::{self, Ask},
    },
    crate::sync::Maindata,
    serde_json::{Map, Value, json},
    std::time::{Duration, Instant},
};

const TORRENTS: usize = 10_000;
const UPLOADING: usize = 1_000;
const CATEGORIES: [&str; 4] = ["tv", "movies", "linux", ""];
/// 2026-12-21 00:00 UTC.
const START: i64 = 1_797_811_200;

fn hash(index: usize) -> String {
    format!("{index:040x}")
}

fn full() -> Value {
    let torrents: Map<String, Value> = (0..TORRENTS)
        .map(|i| {
            (hash(i), json!({
                "name": format!("Some.Show.S{:02}E{:02}.1080p.WEB-DL.mkv", i % 30, i % 24),
                "category": CATEGORIES[i % 4],
                "tracker": format!("https://tracker{}.example/announce/0123456789abcdef", i % 6),
                "uploaded": 0, "downloaded": 0, "upspeed": 0,
            }))
        })
        .collect();
    json!({ "rid": 1, "full_update": true, "torrents": torrents })
}

/// The uploading torrents' counters after `seconds`.
fn delta(seconds: i64) -> Value {
    let torrents: Map<String, Value> = (0..UPLOADING)
        .map(|i| {
            let rate = i64::try_from(1000 + i).unwrap();
            (
                hash(i * 7),
                json!({ "uploaded": rate * seconds, "upspeed": rate }),
            )
        })
        .collect();
    json!({ "rid": seconds + 2, "torrents": torrents })
}

/// The median and the 99th percentile, in milliseconds.
fn summary(mut times: Vec<Duration>) -> (f64, f64) {
    times.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    (
        ms(times[times.len() / 2]),
        ms(times[times.len() * 99 / 100]),
    )
}

#[test]
#[ignore = "measures statistics recording; run it with --release --nocapture"]
fn bench() {
    let mut data = Maindata::default();
    data.apply(&full());
    let mut sampler = Sampler::default();
    let mut pending = Pending::default();
    let path = std::env::temp_dir().join(format!(
        "riptide-stats-bench-{}.sqlite3",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let mut store = Store::open(&path).unwrap();
    sampler.sample(&data, START, false);

    // A poll a second: the provider's share, the worker's share.
    let (mut polls, mut takes, mut idle) = (Vec::new(), Vec::new(), Vec::new());
    for second in 1..=300 {
        data.apply(&delta(second));
        let started = Instant::now();
        let sample = sampler.sample(&data, START + second, false);
        polls.push(started.elapsed());
        assert_eq!(sample.moved.len(), UPLOADING);
        let started = Instant::now();
        pending.add(&sample, 0);
        takes.push(started.elapsed());
        let started = Instant::now();
        sampler.sample(&data, START + second, false);
        idle.push(started.elapsed());
    }
    store.write(&pending, START + 300).unwrap();
    pending = Pending::default();

    // A day, a sample every ten seconds, written every minute.
    let mut writes = Vec::new();
    let mut seconds = 300;
    while seconds < 86_400 {
        seconds += 10;
        data.apply(&delta(seconds));
        pending.add(&sampler.sample(&data, START + seconds, false), 0);
        if seconds % 60 == 0 {
            let started = Instant::now();
            store.write(&pending, START + seconds).unwrap();
            writes.push(started.elapsed());
            pending = Pending::default();
        }
    }
    let mut pages = Vec::new();
    for period in ["30m", "day", "week", "month"] {
        let ask = Ask {
            id: 1,
            period: Period::find(period).unwrap(),
            torrent: None,
            span: None,
        };
        let started = Instant::now();
        let page = worker::answer(&store, &pending, &ask, START + seconds, 0);
        pages.push((period, started.elapsed()));
        assert_eq!(page["recorded"], true);
        let tab = Ask {
            torrent: Some(hash(7)),
            ..ask
        };
        let started = Instant::now();
        worker::answer(&store, &pending, &tab, START + seconds, 0);
        pages.push((
            if period == "day" {
                "tab day"
            } else {
                "tab"
            },
            started.elapsed(),
        ));
    }
    let (totals, traffic) = store.rows();
    drop(store);
    let bytes: u64 = ["", "-wal"]
        .iter()
        .filter_map(|suffix| std::fs::metadata(format!("{}{suffix}", path.display())).ok())
        .map(|m| m.len())
        .sum();
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    let (poll, poll_max) = summary(polls);
    let (quiet, quiet_max) = summary(idle);
    let (take, take_max) = summary(takes);
    let (write, write_max) = summary(writes);
    println!(
        "{}",
        json!({
            "torrents": TORRENTS,
            "uploading": UPLOADING,
            "poll_median_ms": format!("{poll:.3}"),
            "poll_p99_ms": format!("{poll_max:.3}"),
            "quiet_poll_median_ms": format!("{quiet:.4}"),
            "quiet_poll_p99_ms": format!("{quiet_max:.4}"),
            "worker_take_median_ms": format!("{take:.3}"),
            "worker_take_p99_ms": format!("{take_max:.3}"),
            "minute_write_median_ms": format!("{write:.2}"),
            "minute_write_p99_ms": format!("{write_max:.2}"),
            "pages_ms": pages.iter().map(|(p, d)| format!("{p} {:.1}", d.as_secs_f64() * 1000.0)).collect::<Vec<_>>(),
            "after_a_day": { "totals_rows": totals, "traffic_rows": traffic, "mib": bytes / (1024 * 1024) },
        })
    );
}
