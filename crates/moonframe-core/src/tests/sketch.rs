//! A window as a small picture, which keeps its layout.

use super::*;

struct Drawn {
    marks: Vec<(Vec<f32>, String)>,
    all: Data,
}

fn draw(view: &str) -> Option<Drawn> {
    let source = format!("return mod {{ view = function() {view} end }}");
    let dir = app(&[("page", &source)]);
    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let all = ws.window_sketch("page", None)?;
    let marks = all.get("marks").and_then(Data::as_str).unwrap();
    let marks = marks.split(';').map(|mark| {
        let parts: Vec<&str> = mark.splitn(5, ',').collect();
        let sizes = parts[..4].iter().map(|size| size.parse().unwrap());
        (sizes.collect(), parts[4].to_owned())
    });
    Some(Drawn {
        marks: marks.collect(),
        all,
    })
}

/// The boxes painted in `ink`.
fn boxes(view: &str, ink: &str) -> Vec<Vec<f32>> {
    let drawn = draw(view).unwrap();
    let inked = drawn.marks.into_iter().filter(|(_, name)| name == ink);
    inked.map(|(rect, _)| rect).collect()
}

#[test]
fn boxes_are_where_the_window_has_them() {
    let row = r#"return ui.column { padding = "large", gap = "none",
      ui.row { gap = "small", height = 100,
        ui.column { grow = true, style = { background = "accent" } },
        ui.column { width = 200, style = { background = "accent" } } },
      ui.row { justify = "between", align = "center", height = 60,
        ui.row { width = 40, height = 20, style = { background = "accent" } },
        ui.row { width = 40, height = 20, style = { background = "accent" } } } }"#;
    assert_eq!(boxes(row, "accent"), [
        [16., 16., 644., 100.],
        [664., 16., 200., 100.],
        [16., 136., 40., 20.],
        [824., 136., 40., 20.],
    ]);
    let wrapped = r#"local days = {}
      for day = 1, 5 do
        table.insert(days, ui.column { width = 400, height = 50, style = { background = "accent" } })
      end
      return ui.row { wrap = true, gap = "none", table.unpack(days) }"#;
    assert_eq!(boxes(wrapped, "accent")[2..4], [[0., 50., 400., 50.], [
        400., 50., 400., 50.
    ]]);
}

#[test]
fn text_is_a_bar_and_never_its_words() {
    let drawn = draw(
        r#"return ui.column { ui.text { "A secret", size = "title" }, ui.row { style = { opacity = 0 }, ui.text "hidden" } }"#,
    )
    .unwrap();
    assert_eq!(drawn.marks.len(), 1);
    assert!(!format!("{:?}", drawn.all).contains("secret"));
}

#[test]
fn a_map_is_named_and_what_is_below_the_window_is_left_out() {
    let drawn = draw(
        r#"return ui.column { grow = true, ui.map { grow = true, center = { 37.7, -122.4 } } }"#,
    );
    let block = drawn.unwrap().all.get("block").cloned().unwrap();
    assert_eq!(block.get("icon"), Some(&"map".into()));

    let long = r#"local rows = {}
      for row = 1, 100 do
        table.insert(rows, ui.row { height = 100, style = { background = "accent" } })
      end
      return ui.column { grow = true, scroll = true, gap = "none", table.unpack(rows) }"#;
    assert_eq!(boxes(long, "accent").len(), 7);
}

#[test]
fn a_window_that_draws_nothing_has_no_picture() {
    assert!(draw("return ui.column {}").is_none());
}

#[test]
fn rows_that_wrap_in_each_other_are_measured_once_each() {
    let nested = r#"local view = ui.row { height = 20, width = 20, style = { background = "accent" } }
      for _ = 1, 40 do
        view = ui.row { wrap = true, gap = "none", view, ui.text "." }
      end
      return view"#;
    let started = std::time::Instant::now();
    // On the stack the app reads views with.
    let drawn = std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(|| boxes(nested, "accent").len());
    assert_eq!(drawn.unwrap().join().unwrap(), 1);
    // Twice at each level, it would not end.
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}
