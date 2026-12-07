//! What building a view of many fields costs: an update and a view of 200
//! multiline `ui.input`s, without marks and with them, to compare a change
//! to how a field is read before and after on one machine.

use super::*;

/// Microseconds for one update and view, the median of nine runs.
fn per_update(marks: &str) -> f64 {
    let source = format!(
        "return mod {{
          init = function() return {{ n = 0 }} end,
          update = function(state, msg) state.n += 1 end,
          view = function(state)
            local fields = {{}}
            for i = 1, 200 do
              fields[i] = ui.input {{
                id = `f{{i}}`, value = `Hi @Ada and @Grace {{i}}`, multiline = true,
                placeholder = 'Write', {marks}
              }}
            end
            return ui.column {{ ui.text {{ `n {{state.n}}` }}, table.unpack(fields) }}
          end,
        }}"
    );
    let dir = app(&[("fields", &source)]);
    let mut workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    const ROUNDS: usize = 200;
    let mut runs: Vec<f64> = (0..9)
        .map(|_| {
            let start = std::time::Instant::now();
            for _ in 0..ROUNDS {
                workspace.send("fields", "fields", Data::from("tick"));
                std::hint::black_box(workspace.slot("fields").unwrap().view());
            }
            start.elapsed().as_secs_f64() * 1e6 / ROUNDS as f64
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    runs[runs.len() / 2]
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core input_view_cost -- --ignored --nocapture"]
fn input_view_cost() {
    println!("200 fields: {:.1} us/update+view", per_update(""));
    println!(
        "200 fields with two marks each: {:.1} us/update+view",
        per_update("marks = { { 4, 7 }, { 13, 18 } }")
    );
}
