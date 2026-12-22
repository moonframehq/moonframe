use {
    super::{Moves, REST, Step},
    crate::motion::{Leaves, ListRow},
    moonframe_core::{Curve, Node, Transition, TransitionKind},
    std::{
        rc::Rc,
        time::{Duration, Instant},
    },
};

const LENGTH: Duration = Duration::from_millis(200);

/// Rows 20 high, in this order from row `start`.
fn rows(keys: &[&str], start: usize) -> Vec<ListRow> {
    keys.iter()
        .enumerate()
        .map(|(at, key)| ListRow {
            key: Some((*key).to_owned()),
            index: start + at,
            top: 20.0 * (start + at) as f32,
            height: 20.0,
            leaves: Some(Leaves {
                node: Rc::new(Node::Spacer),
                transition: Transition {
                    kind: TransitionKind::Slide,
                    duration: LENGTH,
                    curve: Curve::Linear,
                    delay: Duration::ZERO,
                },
            }),
            leaving: false,
            moving: None,
        })
        .collect()
}

fn offsets(moves: &Moves, count: usize) -> Vec<f32> {
    (0..count)
        .map(|at| moves.at(at).unwrap_or(REST).offset.round())
        .collect()
}

#[test]
fn rows_that_change_order_ease_from_where_they_were() {
    let start = Instant::now();
    let mut now = rows(&["c", "a", "b"], 0);
    let moves = Moves::plan(&rows(&["a", "b", "c"], 0), &mut now, 0.0, 100.0, start);
    assert_eq!(offsets(&moves, 3), [40.0, -20.0, -20.0]);
    // The next frames go on from there, and end in place.
    let mut later = rows(&["c", "a", "b"], 0);
    let moves = Moves::plan(&now, &mut later, 0.0, 100.0, start + LENGTH / 2);
    assert_eq!(offsets(&moves, 3), [20.0, -10.0, -10.0]);
    let mut end = rows(&["c", "a", "b"], 0);
    let moves = Moves::plan(&later, &mut end, 0.0, 100.0, start + LENGTH);
    assert!(!moves.any());
}

#[test]
fn a_change_mid_way_starts_from_where_the_rows_are() {
    let start = Instant::now();
    let mut now = rows(&["b", "a"], 0);
    Moves::plan(&rows(&["a", "b"], 0), &mut now, 0.0, 100.0, start);
    let mut back = rows(&["a", "b"], 0);
    let moves = Moves::plan(&now, &mut back, 0.0, 100.0, start + LENGTH / 4);
    assert_eq!(offsets(&moves, 2), [5.0, -5.0]);
}

#[test]
fn rows_arriving_or_going_move_nothing() {
    let start = Instant::now();
    for keys in [&["n", "a", "b", "c"][..], &["a", "c"]] {
        let mut now = rows(keys, 0);
        assert!(!Moves::plan(&rows(&["a", "b", "c"], 0), &mut now, 0.0, 100.0, start).any());
    }
}

#[test]
fn a_row_from_out_of_what_was_built_fades_in() {
    let mut now = rows(&["z", "b", "a"], 0);
    let moves = Moves::plan(&rows(&["a", "b"], 0), &mut now, 0.0, 100.0, Instant::now());
    assert_eq!(
        moves.at(0),
        Some(Step {
            offset: 0.0,
            shows: 0.0
        })
    );
    assert_eq!(moves.at(1), None);
}

#[test]
fn a_long_way_starts_just_out_of_the_box() {
    let mut now = rows(&["b", "a"], 0);
    let mut before = rows(&["a", "b"], 0);
    before[1].top = 900.0;
    let moves = Moves::plan(&before, &mut now, 0.0, 100.0, Instant::now());
    assert_eq!(offsets(&moves, 2), [100.0, -20.0]);
}

#[test]
fn a_box_scrolled_along_with_its_rows_leaves_them_where_they_show() {
    // "c" and "d" keep their place in the box, which scrolled with them.
    let mut now = rows(&["b", "a", "n", "c", "d"], 0);
    let moves = Moves::plan(
        &rows(&["a", "b", "c", "d"], 0),
        &mut now,
        20.0,
        100.0,
        Instant::now(),
    );
    assert_eq!(moves.at(3), None);
    assert_eq!(moves.at(4), None);
}
