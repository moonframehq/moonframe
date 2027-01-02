//! What a provider's data costs to share in every main window
//! (`Handle::publish`) and in one alone (`Handle::publish_to`): from the
//! event to the layouts built anew. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::window_publish_bench -- --ignored --nocapture

use {
    crate::{
        app::{Hub, main_windows},
        open_main_window,
    },
    gpui_kit::TestAppContext,
    moonframe_core::Data,
    moonframe_providers::Event,
    std::time::{Duration, Instant},
};

const WARMUP: usize = 200;
const SAMPLES: usize = 2_000;

/// Data unlike the last, as large as a list a window shows.
fn rows(turn: usize) -> Data {
    Data::List(
        (0..200)
            .map(|row| Data::from(format!("row {row} of {turn}")))
            .collect(),
    )
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn publishing_to_one_window_and_to_every_one(cx: &mut TestAppContext) {
    let (_dir, _two) = super::windows::two_windows(cx);
    for windows in [2, 4, 8] {
        while cx.update(|cx| main_windows(cx).len()) < windows {
            cx.update(open_main_window);
            cx.run_until_parked();
        }
        let measure = |what: &str, event: fn(Data) -> Event| {
            let mut samples: Vec<Duration> = (0..WARMUP + SAMPLES)
                .map(|turn| {
                    let event = event(rows(turn));
                    cx.update(|cx| {
                        let start = Instant::now();
                        Hub::drain_event(event, cx);
                        start.elapsed()
                    })
                })
                .skip(WARMUP)
                .collect();
            samples.sort_unstable();
            println!(
                "{windows} windows, {what}: p50={:?} p95={:?} p99={:?}",
                samples[SAMPLES / 2],
                samples[SAMPLES * 95 / 100],
                samples[SAMPLES * 99 / 100],
            );
        };
        measure("publish   ", |data| Event::Published {
            provider: "echo".to_owned(),
            data,
        });
        measure("publish_to", |data| Event::PublishedTo {
            provider: "echo".to_owned(),
            window: 1,
            data,
        });
    }
}
