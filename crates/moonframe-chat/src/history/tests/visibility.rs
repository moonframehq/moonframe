use super::*;

fn switched() -> State {
    let mut state = State::default();
    let window = (Origin::from(Some(1)), "shell".into());
    state.show("c0");
    state.history.view(window.clone(), ["c0"]);
    state.show("c1");
    state.history.view(window, ["c1", "side"]);
    state
}

#[test]
fn only_visible_panes_in_open_windows_wake_the_provider() {
    let mut state = switched();
    assert!(state.shown.rank("c0").is_some());
    let other = Origin::from(Some(2));
    state.history.view((other, "shell".into()), ["c0"]);
    for id in ["c0", "side", "c1"] {
        state.frames = Default::default();
        state.touch(id);
        assert!(state.request_frame(id));
    }
    state.frames = Default::default();
    state.history.closed(other);
    assert!(!state.request_frame("c0"));
    state
        .history
        .view((Origin::from(Some(1)), "shell".into()), [] as [&str; 0]);
    assert!(!state.request_frame("side"));
    assert!(!state.request_frame("c1"));
}

#[test]
#[ignore = "manual timing of foreground and hidden transcript updates"]
fn switched_stream_cost() {
    let mut state = switched();
    state.chats = (0..2)
        .map(|n| room::tests::busy(n, 30, Phase::Live))
        .collect();
    let rest = json!({"chats":[]});
    for id in ["c0", "c1"] {
        for recent in [true, false] {
            let mut wakes = 0;
            let mut samples = Vec::new();
            for _ in 0..100 {
                state.frames = Default::default();
                state.touch(id);
                let start = Instant::now();
                let wake = if recent {
                    state.shown.rank(id).is_some()
                } else {
                    state.request_frame(id)
                };
                if wake {
                    wakes += 1;
                    std::hint::black_box(room::share(&state.chats, &state.shown, false, 0, &rest));
                }
                samples.push(start.elapsed());
            }
            samples.sort();
            println!(
                "{id} recent={recent} wakes={wakes}/100 p50={:?} p95={:?}",
                samples[50], samples[95]
            );
        }
    }
}
