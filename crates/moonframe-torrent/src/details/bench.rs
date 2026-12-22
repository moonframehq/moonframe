//! How long the journal takes to look at one sync on a large library,
//! beside the provider's tick (`crate::bench`): it runs once a poll, on the
//! provider's thread. Ignored: it only measures.
//!
//! ```sh
//! cargo test --release -p moonframe-torrent bench_journal -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::Journal,
    crate::{
        bench::{delta, full, millis},
        sync::Maindata,
    },
    serde_json::json,
    std::time::Instant,
};

#[test]
#[ignore = "measures the journal's look at each sync; run it with --release --nocapture"]
fn bench_journal() {
    for count in [100, 1_000, 5_000, 10_000] {
        let mut data = Maindata::default();
        data.apply(&full(count));
        let mut journal = Journal::in_memory("http://localhost:8080");
        journal.observe(&data, false, 0);
        let mut ticks = Vec::new();
        for tick in 0..30 {
            data.apply(&delta(count, tick));
            let started = Instant::now();
            journal.observe(&data, false, 0);
            ticks.push(started.elapsed());
        }
        ticks.sort();
        println!(
            "{}",
            json!({
                "journal_torrents": count,
                "median_ms": format!("{:.3}", millis(ticks[ticks.len() / 2])),
                "max_ms": format!("{:.3}", millis(ticks[ticks.len() - 1])),
            })
        );
    }
}
