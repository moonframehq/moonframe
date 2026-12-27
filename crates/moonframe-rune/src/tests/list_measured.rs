//! `scroll_to` on a `ui.list` whose rows are as tall as what they hold:
//! Rune lays all of its rows out, and goes to a `y` or a row among them.

use super::*;

fn run(window: &mut Runtime<Ui>) {
    for _ in 0..12 {
        window.update(|ui, tx| {
            poll(ui, 0., tx);
        });
        settle(window);
    }
}

#[test]
fn a_list_of_rows_as_tall_as_what_they_hold_goes_where_it_is_asked() {
    let dir = folder(
        r#"
        return mod {
            init = function() return { target = nil } end,
            update = function(state, msg) state.target = msg end,
            view = function(state)
                return ui.column {grow=true, ui.list {
                    height = 200, count = 100, row_height = { estimate = 90 }, scroll_to = state.target,
                    row = function(i) return ui.row { height = 30, ui.text(`line {i}`) } end,
                }}
            end,
        }
    "#,
    );
    let mut window = Runtime::new(
        Ui::open(dir.path().to_owned(), None),
        view,
        (600., 400.),
        Env::new(true, 2.),
    );
    run(&mut window);
    let top = |window: &Runtime<Ui>, line: &str| {
        rect_of(window, |el| el.text.as_deref() == Some(line))[1]
    };
    let send = |window: &mut Runtime<Ui>, key: &str, value: i64| {
        window.update(|ui, _| {
            ui.send(
                moonframe_core::SHELL,
                moonframe_core::SHELL,
                Data::map([(key, Data::Integer(value))]),
            );
        });
        run(window);
    };
    let first = top(&window, "line 1");
    send(&mut window, "y", 900);
    let there = top(&window, "line 31");
    assert!((there - first).abs() < 1., "{there} {first}");
    send(&mut window, "row", 100);
    let last = top(&window, "line 100");
    assert!((0. ..200.).contains(&last), "{last}");
    send(&mut window, "row", 1);
    assert!((top(&window, "line 1") - first).abs() < 1.);
}
