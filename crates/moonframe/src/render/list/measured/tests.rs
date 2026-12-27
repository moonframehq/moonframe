use {
    super::{Sized, capped, keys, reading},
    moonframe_core::{List, ListWindow, RowHeights, SHELL, Workspace},
    std::fs,
};

/// A list of the rows `keys` gives, as the shell shows it.
fn list(keys: &str) -> List {
    let dir = tempfile::tempdir().unwrap();
    let source = format!(
        r#"local keys = {keys}
return mod {{ view = function() return ui.list {{ id = "rows", count = #keys, row_height = {{ estimate = 50 }},
    row = function(i) return ui.row {{ key = keys[i], ui.text(keys[i]) }} end }} end }}"#
    );
    fs::write(dir.path().join("main.luau"), source).unwrap();
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    workspace.list(SHELL, "rows").unwrap().clone()
}

/// What `list` keeps once its rows measured 10, 20, 30 and so on.
fn sized(list: &List) -> Sized {
    let mut sized = Sized::new(&list.id);
    sized.start = list.start;
    sized.keys = keys(list);
    sized.rows = (1..=list.count).map(|i| (i as f32 * 10.0, true)).collect();
    sized
}

fn after(before: &str, now: &str) -> Vec<f32> {
    let mut sized = sized(&list(before));
    sized.follow(&list(now), 50.0);
    sized.rows.iter().map(|row| row.0).collect()
}

#[test]
fn heights_stay_with_their_rows() {
    let before = r#"{"a", "b", "c"}"#;
    // At the end, above, among them; and as some go.
    assert_eq!(after(before, r#"{"a", "b", "c", "d"}"#), [
        10.0, 20.0, 30.0, 50.0
    ]);
    assert_eq!(after(before, r#"{"x", "y", "a", "b", "c"}"#), [
        50.0, 50.0, 10.0, 20.0, 30.0
    ]);
    assert_eq!(after(before, r#"{"b", "c"}"#), [20.0, 30.0]);
    let among = after(before, r#"{"a", "x", "b", "c"}"#);
    assert_eq!((among[0], among[2], among[3]), (10.0, 20.0, 30.0));
    assert!(after(before, "{}").is_empty());
}

#[test]
fn a_row_first_drawn_as_it_shows_is_not_the_one_kept_in_place() {
    let heights = RowHeights::Same(50.0);
    // Shows rows 2 to 5; row 2 was never drawn before.
    let kept = |known: usize| reading(&heights, 0, 10, (110.0, 150.0), |index| index >= known);
    assert_eq!(kept(3), Some(3));
    assert_eq!(kept(0), Some(2));
    assert_eq!(kept(9), Some(2), "none was: the first");
}

#[test]
fn very_short_rows_build_those_showing_first() {
    // 1 pixel each, 800 showing, three quarters of a box past each edge.
    let rows = capped(4400..6400, &(5000..5801));
    assert!(rows.start <= 5000 && rows.end >= 5801, "{rows:?}");
    assert_eq!(rows.len(), ListWindow::MAX);
    assert_eq!(capped(0..90, &(20..50)), 0..90);
}
