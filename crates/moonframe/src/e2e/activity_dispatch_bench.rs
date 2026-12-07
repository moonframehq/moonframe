//! End-to-end host input hook benchmark: measures full `MoonframeApp::dispatch_via`
//! (`workspace.dispatch` + `flush` + `record_dispatch` + `Event::from_message` +
//! `ActivityLog::record` + `hub.note_activity`) with Tailor off vs on, plus
//! `record_typing` + `hub.note_activity`. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::activity_dispatch_bench -- --ignored --nocapture

use {
    super::*,
    moonframe_activity::Via,
    moonframe_core::{Action, Data},
    std::{
        collections::BTreeMap,
        time::{Duration, Instant},
    },
};

const APP: &str = r##"
return mod {
	init = function() return { count = 0 } end,
	update = function(state, msg)
		state.count += 1
		return state
	end,
	view = function(state)
		return ui.column {
			ui.text { `count: {state.count}` },
		}
	end,
}
"##;

fn percentile(sorted: &[Duration], pct: usize) -> Duration {
    sorted[(sorted.len() * pct) / 100]
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn full_host_input_dispatch_before_and_after(cx: &mut TestAppContext) {
    const WARMUP: usize = 200;
    const SAMPLES: usize = 2_000;

    let action = Action::Send {
        to: None,
        msg: Data::Map(BTreeMap::from([
            ("msg".to_owned(), Data::from("toggle-left")),
            ("panel".to_owned(), Data::from("sidebar")),
            ("open".to_owned(), Data::Bool(false)),
        ])),
    };

    let mut measure_dispatch = |with_activity: bool| -> Vec<Duration> {
        let window = open(cx, APP);
        let app = window.app.clone();
        if with_activity {
            window.cx.update(|_, cx| {
                app.update(cx, |app, cx| app.enable_test_activity(cx));
            });
        }
        for _ in 0..WARMUP {
            window.cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.dispatch_via("shell", &action, Via::Click, None, window, cx);
                });
            });
        }
        let mut samples = Vec::with_capacity(SAMPLES);
        for _ in 0..SAMPLES {
            let elapsed = window.cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let t0 = Instant::now();
                    app.dispatch_via("shell", &action, Via::Click, None, window, cx);
                    t0.elapsed()
                })
            });
            samples.push(elapsed);
        }
        samples.sort_unstable();
        samples
    };

    let before = measure_dispatch(false);
    let after = measure_dispatch(true);

    // Also measure `record_typing` + `hub.note_activity` directly.
    let typing_window = open(cx, APP);
    let typing_app = typing_window.app.clone();
    typing_window.cx.update(|_, cx| {
        typing_app.update(cx, |app, cx| app.enable_test_activity(cx));
    });
    for _ in 0..WARMUP {
        typing_window.cx.update(|_, cx| {
            typing_app.update(cx, |app, cx| app.record_typing("shell", "search", cx));
        });
    }
    let mut typing = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let elapsed = typing_window.cx.update(|_, cx| {
            typing_app.update(cx, |app, cx| {
                let t0 = Instant::now();
                app.record_typing("shell", "search", cx);
                t0.elapsed()
            })
        });
        typing.push(elapsed);
    }
    typing.sort_unstable();

    let delta_p50 = percentile(&after, 50).saturating_sub(percentile(&before, 50));
    println!(
        "dispatch_via without Tailor (n={SAMPLES}): p50={:?} p95={:?} p99={:?}",
        percentile(&before, 50),
        percentile(&before, 95),
        percentile(&before, 99),
    );
    println!(
        "dispatch_via with Tailor    (n={SAMPLES}): p50={:?} p95={:?} p99={:?} (delta p50={delta_p50:?})",
        percentile(&after, 50),
        percentile(&after, 95),
        percentile(&after, 99),
    );
    println!(
        "record_typing + note_activity (n={SAMPLES}): p50={:?} p95={:?} p99={:?}",
        percentile(&typing, 50),
        percentile(&typing, 95),
        percentile(&typing, 99),
    );
}
