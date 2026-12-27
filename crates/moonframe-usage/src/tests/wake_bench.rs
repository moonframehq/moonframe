//! What the provider costs while nothing is read: how often it wakes, and
//! what one wake costs.
//!
//! `cargo test --release -p moonframe-usage wake_bench -- --ignored --nocapture`

use {super::*, std::hint::black_box};

#[test]
#[ignore = "a benchmark"]
fn wake_bench() {
    const RUNS: u32 = 20_000;
    let now = SystemTime::now();
    let window = |kind, hours: u64, used| {
        Window::new(
            kind,
            used,
            Some(now + Duration::from_secs(hours * 1800)),
            Some(Duration::from_secs(hours * 3600)),
        )
    };
    let readings = ["claude", "codex", "copilot"]
        .into_iter()
        .map(|id| {
            let provider = registry::find(id).unwrap();
            let windows = vec![
                window(Kind::Session, 5, 42.),
                window(Kind::Weekly, 168, 61.),
            ];
            Reading {
                provider,
                report: Some(Report::new(provider, Account::default(), windows)),
                error: None,
                access: None,
            }
        })
        .collect();
    let usage = Usage::showing(Host::Local, readings);
    let config = UsageConfig::default();
    let started = Instant::now();
    for _ in 0..RUNS {
        black_box(publish::usage(&usage, &config, Some(&Host::Local)));
    }
    let wake = started.elapsed() / RUNS;
    println!(
        "one wake with three services: {wake:?}; asleep between reads for {:?}",
        UsageProvider::default().next_tick()
    );
}
