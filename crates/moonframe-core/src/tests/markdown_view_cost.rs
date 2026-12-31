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

/// Microseconds for an update and view of 50 chat answers of `text`, each
/// about 2 KB; with `streams`, of one of 18 KB that grows at each.
fn per_answer_view(text: &str, streams: bool) -> f64 {
    let dir = tempfile::tempdir().unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/components");
    // chat-markdown reads chat-colors, and draws a machine's screen with
    // machine-screen.
    for name in ["chat-colors", "chat-markdown", "machine-screen"] {
        write(
            dir.path(),
            &format!("components/{name}.luau"),
            &fs::read_to_string(app.join(format!("{name}.luau"))).unwrap(),
        );
    }
    let rows = if streams {
        r#"table.insert(rows, markdown { text = string.rep(TEXT, 9) .. string.rep("more ", state.n), cursor = true })"#
    } else {
        "for i = 1, 50 do table.insert(rows, markdown { text = TEXT }) end"
    };
    write(
        dir.path(),
        "main.luau",
        &format!(
            r#"local markdown = use "chat-markdown"
local TEXT = string.rep("A line of an answer: some **bold** words, and `code`.\n\n", 36) .. "{text}\n\n"
return mod {{
    init = function() return {{ n = 0 }} end,
    update = function(state) state.n += 1 end,
    view = function(state)
        local rows = {{ ui.text(tostring(state.n)) }}
        {rows}
        return ui.column(rows)
    end,
}}"#
        ),
    );
    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let mut runs: Vec<f64> = (0..9)
        .map(|_| {
            let start = std::time::Instant::now();
            for _ in 0..100 {
                ws.send(SHELL, SHELL, Data::from("tick"));
            }
            start.elapsed().as_secs_f64() * 1e6 / 100.0
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    runs[runs.len() / 2]
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core chat_answer_view_cost -- --ignored --nocapture"]
fn chat_answer_view_cost() {
    for (name, text) in [
        ("plain", "Done."),
        ("with a size", "Tests :big[pass]."),
        ("with a color", "Tests :green[**pass**]."),
    ] {
        println!(
            "50 answers, {name}: {:.0} us/view; one streaming: {:.0} us/view",
            per_answer_view(text, false),
            per_answer_view(text, true)
        );
    }
}
