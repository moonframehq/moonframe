//! CPU-only dispatch benchmark for an ordinary control and its forwarded message.
#![allow(clippy::unwrap_used)]
use {
    moonframe_core::{Action, Data, SHELL, Workspace},
    std::{fs, time::Instant},
};

#[test]
#[ignore = "run in release with --ignored --nocapture"]
fn message_dispatch_cost() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"
        return mod {
            init = function() return { count = 0 } end,
            update = function(state, msg)
                if msg.action == "start" then
                    return state, { { to = "shell", msg = { action = "finish" } } }
                end
                state.count += 1
                return state
            end,
            view = function(state) return ui.text(tostring(state.count)) end,
        }
    "#,
    )
    .unwrap();
    let mut workspace = Workspace::open(dir.path(), false);
    let action = Action::Send {
        to: None,
        msg: Data::map([("action", "start".into())]),
    };
    let mut samples = Vec::new();
    for step in 0..10_200 {
        let start = Instant::now();
        workspace.dispatch(SHELL, &action);
        if step >= 200 {
            samples.push(start.elapsed().as_nanos());
        }
    }
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    assert_eq!(
        workspace
            .slot(SHELL)
            .unwrap()
            .state_field("count")
            .unwrap()
            .as_i64(),
        Some(10_200)
    );
    samples.sort_unstable();
    println!(
        "dispatch ns p50={} p95={} p99={}",
        samples[5000], samples[9500], samples[9900]
    );
}
