//! What building a view of many markdown blocks costs: an update and a
//! view of 200 `ui.markdown`s with a `link`, to compare a change to how
//! one is read before and after on one machine.

use super::*;

/// Microseconds for one update and view, the median of nine runs.
fn per_update(extra: &str) -> f64 {
    let source = format!(
        "return mod {{
          init = function() return {{ n = 0 }} end,
          update = function(state, msg) state.n += 1 end,
          view = function(state)
            local blocks = {{}}
            for i = 1, 200 do
              blocks[i] = ui.markdown {{ text = `Read [the brief](https://acme.example/{{i}}) now.`, link = 'open', {extra} }}
            end
            return ui.column {{ ui.text {{ `n {{state.n}}` }}, table.unpack(blocks) }}
          end,
        }}"
    );
    let dir = app(&[("blocks", &source)]);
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
                workspace.send("blocks", "blocks", Data::from("tick"));
                std::hint::black_box(workspace.slot("blocks").unwrap().view());
            }
            start.elapsed().as_secs_f64() * 1e6 / ROUNDS as f64
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    runs[runs.len() / 2]
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core markdown_view_cost -- --ignored --nocapture"]
fn markdown_view_cost() {
    println!("200 markdown blocks: {:.1} us/update+view", per_update(""));
    println!(
        "with held = true: {:.1} us/update+view",
        per_update("held = true")
    );
}
