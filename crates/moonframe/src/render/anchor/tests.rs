use {
    super::{Kept, kept_in_place, showing, still_there},
    gpui_kit::px,
    std::time::Instant,
};

fn kept(below: f32, offset: f32) -> Kept {
    Kept {
        showing: vec![("row-11".into(), px(below))],
        offset: px(offset),
        seen: Instant::now(),
    }
}

#[test]
fn a_kept_child_that_moved_down_is_followed() {
    // It was 10 below the column's top (at 100) scrolled 200, so laid out at
    // 310; three rows of 40 came above: laid out at 430, 120 further down.
    let row = kept(10.0, -200.0);
    let below = px(10.0);
    assert_eq!(
        kept_in_place(&row, below, px(430.0), px(100.0), px(-200.0)),
        Some(px(-320.0))
    );
    // Where it was: nothing to do.
    assert_eq!(
        kept_in_place(&row, below, px(310.0), px(100.0), px(-200.0)),
        None
    );
}

#[test]
fn a_wheel_since_moves_the_kept_child_with_everything() {
    // Wheeled 50 further down since: it is where the wheel put it, and rows
    // arriving above keep it there.
    let row = kept(10.0, -200.0);
    let below = px(10.0);
    assert_eq!(
        kept_in_place(&row, below, px(310.0), px(100.0), px(-250.0)),
        None
    );
    assert_eq!(
        kept_in_place(&row, below, px(430.0), px(100.0), px(-250.0)),
        Some(px(-370.0))
    );
}

#[test]
fn the_children_showing_are_kept_only_while_scrolled_down() {
    let laid = || {
        [("a", 100.0), ("b", 140.0), ("c", 180.0)]
            .map(|(key, top)| (key.to_owned(), px(top), px(40.0)))
    };
    let now = Instant::now();
    assert_eq!(showing(laid(), (px(100.0), px(300.0)), px(0.0), now), None);
    // Scrolled 50: "a" (100..140) is gone above, "b" (140..180, now 90..130)
    // shows from 10 above the top, cut, and "c" starts 30 below it: what
    // starts on screen comes first.
    let kept = showing(laid(), (px(100.0), px(300.0)), px(-50.0), now).unwrap();
    assert_eq!(kept.showing, [
        ("c".to_owned(), px(30.0)),
        ("b".to_owned(), px(-10.0))
    ]);
    assert_eq!(kept.offset, px(-50.0));
    // A child taller than the view, cut by the top, is all there is.
    let tall = [("tall".to_owned(), px(0.0), px(1000.0))];
    let kept = showing(tall, (px(100.0), px(300.0)), px(-50.0), now).unwrap();
    assert_eq!(kept.showing, [("tall".to_owned(), px(-150.0))]);
}

#[test]
fn a_keyed_child_below_the_box_is_not_kept() {
    // The box shows 100..200; scrolled 50, unkeyed rows fill it and the
    // first keyed child lies at 260..300 (unscrolled 310): not showing.
    let laid = [("far".to_owned(), px(310.0), px(40.0))];
    assert_eq!(
        showing(laid, (px(100.0), px(200.0)), px(-50.0), Instant::now()),
        None
    );
}

#[test]
fn when_the_first_child_showing_goes_the_next_one_still_there_is_kept() {
    let kept = Kept {
        showing: vec![
            ("step-4".into(), px(-10.0)),
            ("message-5".into(), px(30.0)),
            ("step-6".into(), px(90.0)),
        ],
        offset: px(-200.0),
        seen: Instant::now(),
    };
    // The steps went: the message stays where it was, 30 below the top.
    let laid = [("message-3".to_owned(), 1), ("message-5".to_owned(), 2)];
    assert_eq!(still_there(&kept, &laid), Some((px(30.0), &2)));
    // All of it went: nothing is kept.
    let gone = [("message-9".to_owned(), 3)];
    assert_eq!(still_there(&kept, &gone), None);
}
