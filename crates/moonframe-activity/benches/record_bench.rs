//! Microbenchmark for [`moonframe_activity::ActivityLog::record`] on the main
//! thread. Verifies the Tailor plan's hot-path budget (< 10 µs per event).

use {
    moonframe_activity::{ActivityLog, Event, Via},
    std::time::Instant,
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

    let mut timings_ns = Vec::with_capacity(SAMPLES);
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
        timings_ns.push(t0.elapsed().as_nanos());
    }
    let total = total_start.elapsed();
    log.flush();

    timings_ns.sort_unstable();
    let p50 = timings_ns[SAMPLES / 2];
    let p95 = timings_ns[(SAMPLES * 95) / 100];
    let p99 = timings_ns[(SAMPLES * 99) / 100];
    let mean_ns = total.as_nanos() / SAMPLES as u128;

    println!(
        "moonframe-activity record() ({SAMPLES} events): mean={mean_ns}ns p50={p50}ns p95={p95}ns p99={p99}ns dropped={}",
        log.dropped()
    );
}
