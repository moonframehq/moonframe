use {
    super::{Frame, Moves, REST, Step},
    crate::motion::{Leaves, ListRow, ListRows},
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

/// Every row of a list, `count` of them.
fn all(rows: Vec<ListRow>, seen: Instant) -> ListRows {
    let count = rows.len();
    ListRows { rows, count, seen }
}

/// A box 100 high over a list of `count` rows, not scrolled since.
fn frame(count: usize, at: Instant) -> Frame {
    Frame {
        count,
        scrolled: 0.0,
        height: 100.0,
        reduced: false,
        at,
    }
}

/// The moves from `before` to `now`, each all the list had.
fn plan(before: Vec<ListRow>, now: &mut [ListRow], at: Instant) -> Moves {
    let frame = frame(now.len(), at);
    Moves::plan(Some(&all(before, at)), now, frame)
}

/// Whether anything moves from the rows built `before`, from row `from`, to
/// those built `now`, from row `to`, in a list of 200 rows and then `count`.
fn moves_in_long(before: (&[&str], usize), now: (&[&str], usize), count: usize) -> bool {
    let at = Instant::now();
    let before = ListRows {
        rows: rows(before.0, before.1),
        count: 200,
        seen: at,
    };
    Moves::plan(Some(&before), &mut rows(now.0, now.1), frame(count, at)).any()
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
    let moves = plan(rows(&["a", "b", "c"], 0), &mut now, start);
    assert_eq!(offsets(&moves, 3), [40.0, -20.0, -20.0]);
    // The next frames go on from there, and end in place.
    let mut later = rows(&["c", "a", "b"], 0);
    let moves = plan(now, &mut later, start + LENGTH / 2);
    assert_eq!(offsets(&moves, 3), [20.0, -10.0, -10.0]);
    let mut end = rows(&["c", "a", "b"], 0);
    let moves = plan(later, &mut end, start + LENGTH);
    assert!(!moves.any());
}

#[test]
fn a_move_holds_until_its_delay_is_over() {
    let start = Instant::now();
    let delay = 2 * LENGTH;
    let delayed = |keys: &[&str]| {
        let mut rows = rows(keys, 0);
        for leaves in rows.iter_mut().filter_map(|row| row.leaves.as_mut()) {
            leaves.transition.delay = delay;
        }
        rows
    };
    let mut last = delayed(&["a", "b"]);
    for (after, expected) in [
        (Duration::ZERO, [20.0, -20.0]),
        (delay, [20.0, -20.0]),
        (delay + LENGTH / 2, [10.0, -10.0]),
        (delay + LENGTH, [0.0, 0.0]),
    ] {
        let mut now = delayed(&["b", "a"]);
        let moves = plan(last, &mut now, start + after);
        assert_eq!(offsets(&moves, 2), expected, "{after:?}");
        last = now;
    }
}

#[test]
fn a_change_mid_way_starts_from_where_the_rows_are() {
    let start = Instant::now();
    let mut now = rows(&["b", "a"], 0);
    plan(rows(&["a", "b"], 0), &mut now, start);
    let mut back = rows(&["a", "b"], 0);
    let moves = plan(now, &mut back, start + LENGTH / 4);
    assert_eq!(offsets(&moves, 2), [5.0, -5.0]);
}

#[test]
fn rows_arriving_or_going_move_nothing() {
    let start = Instant::now();
    for keys in [&["n", "a", "b", "c"][..], &["a", "c"], &["n", "a", "b"]] {
        let mut now = rows(keys, 0);
        assert!(!plan(rows(&["a", "b", "c"], 0), &mut now, start).any());
    }
}

#[test]
fn a_row_from_out_of_what_was_built_fades_in() {
    let mut now = rows(&["z", "b", "a"], 0);
    let moves = plan(rows(&["a", "b"], 0), &mut now, Instant::now());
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
fn a_row_not_built_moved_to_the_front_eases_the_others_down() {
    let at = Instant::now();
    let before = ListRows {
        rows: rows(&["a", "b", "c"], 0),
        count: 200,
        seen: at,
    };
    let mut now = rows(&["z", "a", "b"], 0);
    let moves = Moves::plan(Some(&before), &mut now, frame(200, at));
    assert_eq!(offsets(&moves, 3), [0.0, -20.0, -20.0]);
    assert_eq!(moves.at(0).map(|step| step.shows), Some(0.0));
}

#[test]
fn a_row_not_built_moved_in_is_told_from_one_arriving() {
    let before = (&["a", "b", "c", "d"][..], 50);
    // From further down, and from further up.
    assert!(moves_in_long(before, (&["a", "z", "b", "c"], 50), 200));
    assert!(moves_in_long(before, (&["b", "z", "c", "d"], 50), 200));
    // One that arrived made the list longer.
    assert!(!moves_in_long(before, (&["a", "z", "b", "c"], 50), 201));
    // One took the place of a row that was built.
    assert!(!moves_in_long(before, (&["a", "z", "b", "d"], 50), 200));
    assert!(!moves_in_long(before, (&["a", "z", "c", "d"], 50), 200));
}

#[test]
fn scrolling_moves_nothing() {
    let before = (&["a", "b", "c", "d"][..], 50);
    assert!(!moves_in_long(before, (&["c", "d", "e", "f"], 52), 200));
    assert!(!moves_in_long(before, (&["y", "z", "a", "b"], 48), 200));
}

#[test]
fn reduced_motion_ends_moves_at_once() {
    let start = Instant::now();
    let mut now = rows(&["b", "a"], 0);
    plan(rows(&["a", "b"], 0), &mut now, start);
    let mut later = rows(&["b", "a"], 0);
    let reduced = Frame {
        reduced: true,
        ..frame(2, start + LENGTH / 2)
    };
    let moves = Moves::plan(Some(&all(now, start)), &mut later, reduced);
    assert!(!moves.any());
    // And they do not start again once it is off.
    let mut after = rows(&["b", "a"], 0);
    assert!(!plan(later, &mut after, start + LENGTH / 2).any());
}

#[test]
fn a_change_mid_fade_goes_on_from_as_much_as_shows() {
    let start = Instant::now();
    let fading = || {
        let mut now = rows(&["z", "b", "a"], 0);
        plan(rows(&["a", "b"], 0), &mut now, start);
        now
    };
    // "z" stays in place as the others change order, then moves too.
    for (keys, z) in [(["z", "a", "b"], 0), (["a", "z", "b"], 1)] {
        let mut again = rows(&keys, 0);
        let quarter = start + LENGTH / 4;
        let moves = plan(fading(), &mut again, quarter);
        let shows = moves.at(z).unwrap_or(REST).shows;
        assert!((shows - 0.25).abs() < 0.01, "{shows}");
        // The rest of the way to opaque, over the new move.
        let mut later = rows(&keys, 0);
        let moves = plan(again, &mut later, quarter + LENGTH / 2);
        let shows = moves.at(z).unwrap_or(REST).shows;
        assert!((shows - 0.625).abs() < 0.01, "{shows}");
    }
}

#[test]
fn a_long_way_starts_just_out_of_the_box() {
    let mut now = rows(&["b", "a"], 0);
    let mut before = rows(&["a", "b"], 0);
    before[1].top = 900.0;
    let moves = plan(before, &mut now, Instant::now());
    assert_eq!(offsets(&moves, 2), [100.0, -20.0]);
}

#[test]
fn a_box_scrolled_along_with_its_rows_leaves_them_where_they_show() {
    // "c" and "d" keep their place in the box, which scrolled with them.
    let at = Instant::now();
    let mut now = rows(&["b", "a", "n", "c", "d"], 0);
    let before = all(rows(&["a", "b", "c", "d"], 0), at);
    let scrolled = Frame {
        scrolled: 20.0,
        ..frame(5, at)
    };
    let moves = Moves::plan(Some(&before), &mut now, scrolled);
    assert_eq!(moves.at(3), None);
    assert_eq!(moves.at(4), None);
}
