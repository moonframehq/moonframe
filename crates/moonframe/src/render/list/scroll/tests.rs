#![allow(clippy::unwrap_used)]
use {
    crate::render::list::scroll::{Anchor, Pad, anchor, anchored, target},
    moonframe_core::{List, ListAnchor, ListScroll, ListWindow, RowHeights, SHELL, Workspace},
};

const ROW: RowHeights = RowHeights::Same(20.0);

fn rows(start: usize, len: usize, body: &str) -> List {
    let dir = tempfile::tempdir().unwrap();
    let source = format!(
        r#"return mod {{view=function()
        return ui.list {{id="rows", count=100, row_height=20, row=function(i)
            {body}
        end}}
    end}}"#
    );
    std::fs::write(dir.path().join("main.luau"), source).unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    ws.set_list_window(SHELL, "rows", ListWindow { start, len });
    ws.list(SHELL, "rows").unwrap().clone()
}

fn built(start: usize, keys: &[&str]) -> List {
    rows(
        start,
        keys.len(),
        &format!(
            "return ui.row {{key=({{{}}})[i-{start}]}}",
            keys.iter()
                .map(|key| format!("{key:?}"))
                .collect::<Vec<_>>()
                .join(",")
        ),
    )
}

#[test]
fn a_row_comes_into_view_only_as_far_as_needed() {
    // Rows 20 high, a box 100 high scrolled 200: rows 11 to 15 show.
    let to = |row| {
        target(
            ListScroll::Row(row),
            200.0,
            Some(100.0),
            Pad::default(),
            &ROW,
            1000,
        )
    };
    assert_eq!(to(12), 200.0);
    assert_eq!(to(5), 80.0);
    assert_eq!(to(30), 500.0);
    // Past the last row: the last.
    assert_eq!(to(5000), 19_900.0);
    // A y is gone to as it is.
    assert_eq!(
        target(
            ListScroll::Y(4321.0),
            200.0,
            None,
            Pad::default(),
            &ROW,
            1000
        ),
        4321.0
    );
}

#[test]
fn a_row_taller_than_the_box_shows_its_top() {
    let tall = RowHeights::each([20.0, 300.0, 20.0]);
    assert_eq!(
        target(
            ListScroll::Row(2),
            0.0,
            Some(100.0),
            Pad::default(),
            &tall,
            3
        ),
        20.0
    );
}

#[test]
fn the_first_row_showing_is_followed_while_scrolled_down() {
    let rows = built(10, &["k10", "k11", "k12", "k13"]);
    assert_eq!(anchor(0.0, 100., Pad::default(), &rows), None);
    assert_eq!(
        anchor(225.0, 100., Pad::default(), &rows),
        Some(Anchor {
            key: ListAnchor::Explicit("k11".into()),
            index: 11,
            top: 220.0,
            count: 100
        })
    );
    // A row without a key is not followed.
    let mut plain = rows.clone();
    plain.rows.clear();
    assert_eq!(anchor(225.0, 100., Pad::default(), &plain), None);
}

#[test]
fn rows_arriving_above_keep_the_followed_row_in_its_place() {
    let followed = Anchor {
        key: ListAnchor::Explicit("k11".into()),
        index: 11,
        top: 220.0,
        count: 100,
    };
    // Three rows came above: it is the 15th now, 60 further down.
    let mut now = built(10, &["new", "new2", "new3", "k10", "k11"]);
    now.count = 103;
    assert_eq!(anchored(&followed, 225.0, &now), Some(285.0));
    // Where it was: nothing to do.
    let same = built(10, &["k10", "k11"]);
    assert_eq!(anchored(&followed, 225.0, &same), None);
    // Out of the rows built after many arrived: as many rows down.
    let mut far = built(10, &["a", "b"]);
    far.count = 150;
    assert_eq!(anchored(&followed, 225.0, &far), Some(1225.0));
    // Gone, with fewer rows: left where it is.
    far.count = 90;
    assert_eq!(anchored(&followed, 225.0, &far), None);
}

#[test]
fn padding_above_the_rows_moves_where_they_are() {
    let pad = Pad {
        top: 20.0,
        bottom: 0.0,
    };
    // Row 50 under 20 of padding ends at 1020: 920 down in a box 100 high.
    assert_eq!(
        target(ListScroll::Row(50), 0.0, Some(100.0), pad, &ROW, 1000),
        920.0
    );
    // Scrolled 245, 225 into the rows: row 12 shows first.
    let rows = built(10, &["k10", "k11", "k12"]);
    assert_eq!(
        anchor(245.0, 100., pad, &rows).map(|anchor| anchor.index),
        Some(11)
    );
}

#[test]
fn semantic_anchors_require_a_unique_action_and_id_in_both_windows() {
    let before = rows(
        10,
        2,
        r#"return ui.row {msg=i, semantic={action="open", id=if i==12 then "same" else "other"}}"#,
    );
    let followed = anchor(225., 100., Pad::default(), &before).unwrap();
    let mut after = rows(
        10,
        3,
        r#"
        if i==11 then return ui.row {key="same"} end
        return ui.row {msg=i, semantic={action=if i==12 then "archive" else "open", id="same"}}"#,
    );
    after.count = 101;
    assert_eq!(anchored(&followed, 225., &after), Some(245.));
    for count in [100, 102] {
        after.count = count;
        assert_eq!(anchored(&followed, 225., &after), None);
    }
    after.count = 101;
    after.rows.push(after.rows.last().unwrap().clone());
    assert_eq!(anchored(&followed, 225., &after), None);
    assert_eq!(anchor(245., 100., Pad::default(), &after), None);
    after.rows.truncate(2);
    assert_eq!(anchored(&followed, 225., &after), None);
}

/// A list that follows its end has older rows above: what is read stays
/// where it is as they come, at the top too, and as they go.
#[test]
fn a_list_that_follows_its_end_keeps_its_place_at_the_top() {
    // What stands first has no key, as a button.
    let mut top = rows(
        0,
        4,
        r#"return ui.row { key = if i == 1 then nil else `k{i}` }"#,
    );
    top.frame.follow = true;
    let followed = anchor(0., 100., Pad::default(), &top).unwrap();
    assert_eq!((followed.index, followed.top), (1, 20.));
    let mut more = top.clone();
    more.count += 60;
    more.rows.clear();
    assert_eq!(anchored(&followed, 0., &more), Some(1200.));

    let far = Anchor {
        index: 80,
        top: 1600.,
        ..followed
    };
    more.count = top.count - 60;
    assert_eq!(anchored(&far, 1605., &more), Some(405.));
    // Not even the row read is left.
    let gone = Anchor { index: 40, ..far };
    assert_eq!(anchored(&gone, 805., &more), None);
}
