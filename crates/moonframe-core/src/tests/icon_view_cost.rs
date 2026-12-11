//! What building a view of many icons costs: an update and a view of 200
//! `ui.icon`s, bundled and the app's own, to compare a change to how an
//! icon's name is read before and after on one machine.

use super::*;

/// Microseconds for one update and view, the median of nine runs.
fn per_update(name: &str) -> f64 {
    let source = format!(
        "return mod {{
          init = function() return {{ n = 0 }} end,
          update = function(state, msg) state.n += 1 end,
          view = function(state)
            local icons = {{}}
            for i = 1, 200 do
              icons[i] = ui.icon {{ '{name}', tone = 'muted' }}
            end
            return ui.row {{ ui.text {{ `n {{state.n}}` }}, table.unpack(icons) }}
          end,
        }}"
    );
    let dir = app(&[("icons", &source)]);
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
                workspace.send("icons", "icons", Data::from("tick"));
                std::hint::black_box(workspace.slot("icons").unwrap().view());
            }
            start.elapsed().as_secs_f64() * 1e6 / ROUNDS as f64
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    runs[runs.len() / 2]
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core icon_view_cost -- --ignored --nocapture"]
fn icon_view_cost() {
    println!("200 bundled icons: {:.1} us/update+view", per_update("cpu"));
    println!(
        "200 app icons: {:.1} us/update+view",
        per_update("app-share")
    );
}
