//! A synthetic consumer that owns the visible labels and their click bindings.
use {
    super::tests::{tokens, workspace},
    crate::{Action, Data, ListWindow, Node, SHELL},
    std::{
        hint::black_box,
        time::{Duration, Instant},
    },
};

const SOURCE: &str = r#"
    return mod {
        init = function() return {} end,
        update = function(state, msg) state.clicked = msg end,
        view = function(_, app)
            local target = app.target or "A"
            return ui.list { id = "rows", count = 50000, row_height = 20,
                row = function(i)
                    return ui.button { `Row {i}`, msg = `{target}:{i}` }
                end }
        end,
    }
"#;

fn replay(frames: usize, retain: bool) -> (usize, Duration) {
    let (_dir, mut ws) = workspace(SOURCE);
    let window = |start| ListWindow { start, len: 128 };
    ws.set_list_window(SHELL, "rows", window(0));
    let mut key = None;
    let mut buttons = Vec::new();
    let mut builds = 0;
    let started = Instant::now();
    for frame in 0..frames {
        if frame == frames / 3 {
            ws.set_host("target", Data::from("B"));
        } else if frame == frames * 2 / 3 {
            ws.set_list_window(SHELL, "rows", window(1));
        } else {
            ws.render();
        }
        let slot = ws.slot(SHELL).unwrap();
        // This fixture always has a checked tree. Fail the replay on bypass.
        let current = retain.then(|| tokens(slot));
        if current.is_none() || key != current {
            let Some(Node::List(list)) = slot.view() else {
                panic!()
            };
            buttons.clear();
            for row in &list.rows {
                let Node::Button(button) = row else {
                    panic!()
                };
                buttons.push((button.label.clone(), button.action.clone().unwrap()));
            }
            key = current;
            builds += 1;
        }
        black_box(&buttons);
        let expected = if frame < frames / 3 {
            "A:1"
        } else if frame < frames * 2 / 3 {
            "B:1"
        } else {
            "B:2"
        };
        assert!(
            matches!(&buttons[0].1, Action::Send { msg: Data::String(value), .. } if value == expected)
        );
    }
    let elapsed = started.elapsed();
    ws.dispatch(SHELL, &buttons[0].1);
    assert_eq!(ws.shell.state_field("clicked"), Some(Data::from("B:2")));
    (builds, elapsed)
}

#[test]
fn checked_list_projection_rebinds_before_reuse() {
    assert_eq!(replay(12, true).0, 3);
}

#[test]
#[ignore = "timed retained subtree replay"]
fn retained_replay() {
    const FRAMES: usize = 3000;
    let mut samples = [Vec::new(), Vec::new()];
    for round in 0..7 {
        for retain in [round % 2 == 0, round % 2 != 0] {
            let (builds, elapsed) = replay(FRAMES, retain);
            assert_eq!(
                builds,
                if retain {
                    3
                } else {
                    FRAMES
                }
            );
            samples[usize::from(retain)].push(elapsed.as_nanos() / FRAMES as u128);
        }
    }
    for (name, mut times) in ["rebuild", "retain"].into_iter().zip(samples) {
        times.sort_unstable();
        println!(
            "{name} median {} ns/frame, samples {times:?}",
            times[times.len() / 2]
        );
    }
}
