//! A long list in `app`: only the rows shown are converted.

use super::{
    views::{first_text, text_of},
    *,
};

#[test]
fn large_list_in_app_converts_only_visible_rows_and_skips_unchanged_slices() {
    use std::time::{Duration, Instant};

    let viewer = r#"
local calls = 0
return mod {
  view = function(_, app)
    calls += 1
    local rows = app.big
    if not rows then
      return ui.column { ui.text(`{calls} empty`) }
    end
    return ui.column {
      ui.text(`{calls} {#rows}`),
      ui.list {
        id = "rows",
        count = #rows,
        row_height = 24,
        row = function(i)
          local r = rows[i]
          return ui.text(`{r.id}: {r.subject} <{r.sender}>`)
        end,
      },
    }
  end,
}"#;
    let bystander = r#"
return mod {
  init = function() return { n = 0 } end,
  update = function(state) state.n += 1 end,
  view = function(state, app)
    return ui.text(`{state.n} {tostring(app.other)}`)
  end,
}"#;
    let scanner = r#"
return mod {
  view = function(_, app)
    local keys = 0
    for _ in app do keys += 1 end
    return ui.text(`keys:{keys}`)
  end,
}"#;
    let dir = app(&[
        ("viewer", viewer),
        ("bystander", bystander),
        ("scanner", scanner),
    ]);
    // Build a 50,000-row list of maps (mimicking a large inbox).
    let rows: Vec<Data> = (1..=50_000_i64)
        .map(|i| {
            Data::map([
                ("id", Data::Integer(i)),
                ("subject", Data::from(format!("Message subject #{i}"))),
                ("sender", Data::from(format!("user{i}@example.com"))),
                ("unread", Data::Bool(i % 3 == 0)),
            ])
        })
        .collect();

    let publish = || {
        let mut workspace = Workspace::open(dir.path(), false);
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        // Limit the list window to 20 visible rows before publishing the 50k list.
        workspace.set_list_window("viewer", "rows", crate::ListWindow { start: 0, len: 20 });
        let rows = Data::List(rows.clone());
        let start = Instant::now();
        workspace.set_host("big", rows);
        let elapsed = start.elapsed();
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        (workspace, elapsed)
    };
    let limit = Duration::from_millis(250);
    let (mut workspace, mut publish_elapsed) = publish();
    // Other work on the machine can hold one up; code too slow is slow each time.
    for _ in 0..4 {
        if publish_elapsed < limit {
            break;
        }
        (workspace, publish_elapsed) = publish();
    }
    // Generous for an unoptimized build on a busy CI runner (60 ms has been
    // seen on macOS-15): converting all 50k rows instead of the 20 shown
    // takes far longer than this.
    assert!(
        publish_elapsed < limit,
        "initial 50k-row publish+render took {publish_elapsed:?} (expected < 250ms)"
    );

    let list_of = |workspace: &Workspace| -> crate::List {
        let Some(Node::Stack(column)) = workspace.slot("viewer").unwrap().view() else {
            panic!("viewer drew no column");
        };
        let Node::List(list) = &column.children[1] else {
            panic!("no list");
        };
        list.clone()
    };

    let initial = list_of(&workspace);
    assert_eq!(
        (initial.count, initial.start, initial.rows.len()),
        (50_000, 0, 20)
    );
    assert_eq!(
        text_of(&initial.rows[0]),
        "1: Message subject #1 <user1@example.com>"
    );
    assert_eq!(
        text_of(&initial.rows[19]),
        "20: Message subject #20 <user20@example.com>"
    );

    // Scrolling to row 40,000 reads only those 20 rows out of the 50,000-row proxy.
    let mut scroll = |start| {
        let started = Instant::now();
        assert!(workspace.set_list_window("viewer", "rows", crate::ListWindow { start, len: 20 }));
        started.elapsed()
    };
    let limit = Duration::from_millis(50);
    let mut scroll_elapsed = scroll(40_000);
    // As above, from another place each time, or nothing would be read.
    for _ in 0..4 {
        if scroll_elapsed < limit {
            break;
        }
        scroll(20_000);
        scroll_elapsed = scroll(40_000);
    }
    assert!(
        scroll_elapsed < limit,
        "scrolling 50k-row list took {scroll_elapsed:?} (expected < 50ms)"
    );
    let scrolled = list_of(&workspace);
    assert_eq!((scrolled.start, scrolled.rows.len()), (40_000, 20));
    assert_eq!(
        text_of(&scrolled.rows[0]),
        "40001: Message subject #40001 <user40001@example.com>"
    );

    // Unrelated renders must neither re-run `viewer` nor deep-clone/compare `app.big`.
    let before_header = first_text(&workspace, "viewer");
    // The fastest of a few rounds: a busy runner stalls some of them, while
    // touching the 50k rows would slow down every one.
    let unrelated_elapsed = (0..5)
        .map(|round| {
            let start = Instant::now();
            for i in 0..20 {
                workspace.set_host("other", Data::Integer(round * 20 + i));
                workspace.send("bystander", "bystander", Data::Nil);
            }
            start.elapsed()
        })
        .min()
        .unwrap();
    assert_eq!(first_text(&workspace, "viewer"), before_header);
    assert!(
        unrelated_elapsed < Duration::from_millis(100),
        "40 unrelated renders with 50k unchanged slice took {unrelated_elapsed:?}"
    );
}
