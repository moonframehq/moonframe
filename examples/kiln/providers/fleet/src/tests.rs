//! The simulation, run ahead of a made-up clock.

use super::*;

const START: f64 = 1_800_000_000.0;

fn fleet(seconds: usize) -> State {
    let mut state = State::new(START);
    for tick in 1..=seconds * 4 {
        state.advance(START + tick as f64 * TICK);
    }
    state
}

fn shown(state: &State) -> Value {
    serde_json::from_str(&state.out()).unwrap()
}

#[test]
fn the_cells_agree_with_the_counts() {
    let state = fleet(20);
    let out = shown(&state);
    let cells = out["cells"].as_str().unwrap();
    let taken = cells.chars().filter(|cell| *cell != '.').count();
    assert_eq!(cells.len(), SLOTS);
    assert_eq!(out["active"], taken);
    assert!((600..SLOTS).contains(&taken), "{taken} sandboxes");
}

#[test]
fn a_late_tick_spreads_over_the_seconds_it_missed() {
    let mut state = fleet(20);
    state.advance(START + 22.5);
    assert!(shown(&state)["peak"].as_u64().unwrap() < 200);
}

#[test]
fn pausing_holds_a_moment_and_forward_returns_to_now() {
    let mut state = fleet(30);
    state.receive(&json!("back"));
    let then = shown(&state);
    assert_eq!(then["live"], false);
    state.advance(START + 31.0);
    assert_eq!(shown(&state)["cells"], then["cells"]);
    state.receive(&json!("back"));
    assert!(shown(&state)["at"].as_f64() < then["at"].as_f64());
    for _ in 0..3 {
        state.receive(&json!("forward"));
    }
    assert_eq!(shown(&state)["live"], true);
}

#[test]
fn a_pause_shows_the_same_however_long_it_lasts() {
    let mut state = fleet(20);
    state.receive(&json!({ "range": 900 }));
    state.receive(&json!("pause"));
    // The steps alone may change: the moments around it are let go.
    let shown = |state: &State| {
        let mut out = shown(state);
        out["can_back"].take();
        out["can_forward"].take();
        out
    };
    let then = shown(&state);
    for tick in 1..=(REWIND + 300) * 4 {
        state.advance(START + 20.0 + tick as f64 * TICK);
    }
    assert_eq!(shown(&state), then);
    assert_eq!(state.place(), 0);
    for step in ["back", "forward"] {
        state.receive(&json!(step));
        assert_eq!(shown(&state), then);
    }
    // The computer slept.
    state.advance(START + 9_000.0);
    assert_eq!(shown(&state), then);
    state.receive(&json!("pause"));
    assert_eq!(shown(&state)["live"], true);
}

#[test]
fn a_pause_publishes_only_the_steps_it_loses() {
    let mut state = fleet(20);
    state.receive(&json!("pause"));
    state.publish();
    let told: Vec<Value> = (1..=(REWIND + 60) * 4)
        .filter_map(|tick| state.tick(START + 20.0 + tick as f64 * TICK))
        .map(|out| serde_json::from_str(&out).unwrap())
        .collect();
    let steps: Vec<_> = told
        .iter()
        .map(|out| (out["can_back"] == true, out["can_forward"] == true))
        .collect();
    assert_eq!(steps, [(false, true), (false, false)]);
}

#[test]
fn a_sleep_while_paused_turns_the_steps_off() {
    let mut state = fleet(20);
    state.receive(&json!("back"));
    state.publish();
    let out = state.tick(START + 9_000.0).expect("the steps changed");
    let out: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out["live"], false);
    assert_eq!(
        (&out["can_back"], &out["can_forward"]),
        (&json!(false), &json!(false))
    );
    assert!(state.tick(START + 9_000.25).is_none());
}

#[test]
fn rows_keep_to_the_filter_between_choices() {
    for filter in ["starting", "running", "stopping"] {
        let mut state = fleet(20);
        state.receive(&json!({ "filter": filter }));
        for tick in 1..=40 {
            state.advance(START + 20.0 + tick as f64 * TICK);
            let out = shown(&state);
            let rows = out["rows"].as_array().unwrap();
            assert!(rows.len() > ROWS / 2, "{} {filter}", rows.len());
            assert!(rows.iter().all(|row| row["status"] == filter));
        }
    }
}

#[test]
fn failures_are_counted_and_listed_alike() {
    let mut state = fleet(120);
    state.receive(&json!({ "filter": "failed" }));
    for paused in [false, true] {
        if paused {
            state.receive(&json!("pause"));
        }
        for range in [60, 300, 900] {
            state.receive(&json!({ "range": range }));
            let out = shown(&state);
            let failed = out["failed"].as_u64().unwrap() as usize;
            let rows = out["rows"].as_array().unwrap();
            assert!(failed > 0, "none in {range} s");
            assert_eq!(rows.len(), failed.min(ROWS));
            assert!(rows.iter().all(|row| row["status"] == "failed"));
        }
    }
}

#[test]
fn a_pause_finds_every_sandbox_in_the_grid() {
    let mut state = fleet(20);
    state.receive(&json!("pause"));
    let ids: Vec<u32> = state
        .slots
        .iter()
        .flatten()
        .map(|sandbox| sandbox.id)
        .collect();
    for id in ids {
        state.receive(&json!({ "msg": "query", "value": name(id) }));
        assert_eq!(shown(&state)["rows"][0]["id"], name(id));
    }
}

#[test]
fn rows_follow_the_filter_and_a_stopped_one_goes() {
    let mut state = fleet(20);
    state.receive(&json!({ "filter": "running" }));
    let out = shown(&state);
    let rows = out["rows"].as_array().unwrap();
    assert!(rows.iter().all(|row| row["status"] == "running"));
    let id = rows[0]["id"].clone();
    state.receive(&json!({ "msg": "query", "value": id }));
    assert_eq!(shown(&state)["rows"].as_array().unwrap().len(), 1);
    state.receive(&json!({ "pick": id }));
    assert!(shown(&state)["picked"].is_u64());
    state.receive(&json!({ "stop": id }));
    assert_eq!(shown(&state)["rows"][0]["status"], "stopping");
    state.advance(START + 21.0);
    assert!(shown(&state)["picked"].is_null());
}

#[test]
fn every_range_fits_a_hundred_bars_or_so() {
    let mut state = fleet(5);
    for range in [60, 300, 900] {
        state.receive(&json!({ "range": range }));
        let out = shown(&state);
        let bars = out["buckets"]["values"].as_array().unwrap();
        let sum: u64 = bars.iter().filter_map(Value::as_u64).sum();
        assert!(bars.len() <= 101, "{} bars", bars.len());
        assert_eq!(out["created"], sum);
    }
}
