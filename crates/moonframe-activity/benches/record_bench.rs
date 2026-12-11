//! Microbenchmark for [`moonframe_activity::ActivityLog::record`] and
//! [`moonframe_activity::Event::from_message`] on the main thread.
//! Verifies the Tailor plan's hot-path budget (< 10 µs per event).

use {
    moonframe_activity::{ActivityLog, Event, Via},
    moonframe_core::Data,
    std::{collections::BTreeMap, time::Instant},
};

fn main() {
    let dir = match tempfile::tempdir() {
        Ok(dir) => dir,
        Err(error) => {
            eprintln!("tempdir failed: {error}");
            return;
        },
    };
    let db = dir.path().join("activity.sqlite");
    let log = match ActivityLog::open(&db, "bench", false) {
        Ok(log) => log,
        Err(error) => {
            eprintln!("open failed: {error}");
            return;
        },
    };

    const WARMUP: usize = 500;
    const SAMPLES: usize = 10_000;

    let sample_msg = Data::Map(BTreeMap::from([
        ("msg".to_owned(), Data::from("toggle-left")),
        ("panel".to_owned(), Data::from("sidebar")),
        ("open".to_owned(), Data::Bool(false)),
    ]));

    for i in 0..WARMUP {
        log.record(Event::new(
            "bench",
            "shell",
            Via::Click,
            if i % 2 == 0 {
                "toggle-left"
            } else {
                "open-tab"
            },
        ));
    }
    log.flush();

    // 1. Bare `ActivityLog::record()`
    let mut record_ns = Vec::with_capacity(SAMPLES);
    let total_start = Instant::now();
    for i in 0..SAMPLES {
        let ev = Event::new(
            "bench",
            "shell",
            if i % 3 == 0 {
                Via::Key
            } else {
                Via::Click
            },
            "toggle-left",
        );
        let t0 = Instant::now();
        log.record(ev);
        record_ns.push(t0.elapsed().as_nanos());
    }
    let total = total_start.elapsed();
    log.flush();
    record_ns.sort_unstable();
    println!(
        "moonframe-activity record() ({SAMPLES} events): mean={}ns p50={}ns p95={}ns p99={}ns dropped={}",
        total.as_nanos() / SAMPLES as u128,
        record_ns[SAMPLES / 2],
        record_ns[(SAMPLES * 95) / 100],
        record_ns[(SAMPLES * 99) / 100],
        log.dropped()
    );

    // 2. Full `Event::from_message()` + `ActivityLog::record()`
    let mut full_ns = Vec::with_capacity(SAMPLES);
    let full_start = Instant::now();
    for i in 0..SAMPLES {
        let via = if i % 3 == 0 {
            Via::Key
        } else {
            Via::Click
        };
        let t0 = Instant::now();
        let ev = Event::from_message("bench", "shell", via, &sample_msg);
        log.record(ev);
        full_ns.push(t0.elapsed().as_nanos());
    }
    let full_total = full_start.elapsed();
    log.flush();
    full_ns.sort_unstable();
    println!(
        "moonframe-activity from_message()+record() ({SAMPLES} events): mean={}ns p50={}ns p95={}ns p99={}ns",
        full_total.as_nanos() / SAMPLES as u128,
        full_ns[SAMPLES / 2],
        full_ns[(SAMPLES * 95) / 100],
        full_ns[(SAMPLES * 99) / 100],
    );
}
