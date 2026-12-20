use meridian_layout::{Hit, Layout, Point, Rect, ScreenId, WindowId, WindowView};

const A: ScreenId = ScreenId(1);
const B: ScreenId = ScreenId(2);
const C: ScreenId = ScreenId(3);
const X: WindowId = WindowId(1);
const Y: WindowId = WindowId(2);
const Z: WindowId = WindowId(3);
const OUTPUT: Rect = Rect::new(-120, -50, 100, 80);
const FULL: Rect = Rect::new(0, 0, 100, 80);

fn stack() -> Layout {
    let mut layout = Layout::new(OUTPUT);
    for screen in [A, B, C] {
        assert!(layout.add_screen(screen));
    }
    layout
}

#[test]
fn seam_is_half_open_and_input_uses_unclipped_window_origin() {
    let mut l = stack();
    let local = Rect::new(-10, -20, 50, 90);
    l.add_window(A, X, local);
    l.add_window(B, Y, FULL);
    l.add_window(C, Z, FULL);
    assert!(l.begin_drag(-50));
    assert!(l.drag_to(-20));
    let screens: Vec<_> = l.visible_screens().map(|s| (s.id, s.clip)).collect();
    assert_eq!(screens, [
        (B, Rect::new(-120, -50, 100, 30)),
        (A, Rect::new(-120, -20, 100, 50))
    ]);
    assert_eq!(
        l.visible_windows(A).next(),
        Some(WindowView {
            id: X,
            screen: A,
            local,
            rect: Rect::new(-130, -40, 50, 90),
            clip: Rect::new(-120, -20, 40, 50),
        })
    );
    assert!(l.visible_windows(C).next().is_none());
    assert_eq!(
        l.hit_test(Point::new(-120, -21)),
        Some(Hit {
            screen: B,
            window: Some(Y),
            screen_local: Point::new(0, 29),
            window_local: Some(Point::new(0, 29)),
        })
    );
    assert_eq!(
        l.hit_test(Point::new(-120, -20)),
        Some(Hit {
            screen: A,
            window: Some(X),
            screen_local: Point::new(0, 0),
            window_local: Some(Point::new(10, 20)),
        })
    );
    assert_eq!(
        l.hit_test(Point::new(-80, 29)),
        Some(Hit {
            screen: A,
            window: None,
            screen_local: Point::new(40, 49),
            window_local: None,
        })
    );
    for p in [
        Point::new(-121, 0),
        Point::new(-20, 0),
        Point::new(-60, -51),
        Point::new(-60, 30),
    ] {
        assert_eq!(l.hit_test(p), None);
    }
}

#[test]
fn every_drag_slice_routes_to_last_painted_target() {
    let mut l = stack();
    l.resize_output(Rect::new(-7, -4, 12, 9));
    l.add_window(A, X, Rect::new(-1, -3, 9, 10));
    l.add_window(A, Y, Rect::new(2, 2, 9, 9));
    l.add_window(B, Z, Rect::new(1, 1, 6, 4));
    l.begin_drag(0);
    for offset in 0..=9 {
        l.drag_to(offset);
        for y in -4..5 {
            for x in -7..5 {
                let p = Point::new(x, y);
                let screen = if y < -4 + offset {
                    B
                } else {
                    A
                };
                let painted = l.visible_windows(screen).rev().find(|w| w.clip.contains(p));
                assert_eq!(
                    l.hit_test(p).map(|h| (h.screen, h.window)),
                    Some((screen, painted.map(|w| w.id)))
                );
            }
        }
    }
}

#[test]
fn anchor_survives_clamps_and_cancel_even_when_fully_revealed() {
    let mut l = stack();
    l.add_window(A, X, FULL);
    l.focus(X);
    assert!(!l.drag_to(100));
    assert!(l.begin_drag(-42));
    assert!(!l.begin_drag(30));
    assert!(!l.drag_to(i32::MIN));
    assert!(l.drag_to(i32::MAX));
    assert_eq!(l.offset_y(), 80);
    assert_eq!(l.visible_screens().map(|v| v.id).collect::<Vec<_>>(), [B]);
    assert!(!l.drag_to(100));
    assert!(l.drag_to(-41));
    assert_eq!(l.offset_y(), 1);
    assert!(l.drag_to(100));
    assert!(l.cancel_drag());
    assert_eq!(
        (l.front(), l.offset_y(), l.focused()),
        (Some(A), 0, Some(X))
    );
    assert!(!l.release_drag());
}

#[test]
fn keyboard_and_pointer_share_snap_and_rotation_policy() {
    let mut pointer = stack();
    let mut keys = stack();
    for distance in [39, 40, 80] {
        pointer.begin_drag(-42);
        pointer.drag_to(-42 + distance);
        keys.begin_drag(0);
        keys.drag_to(distance);
        assert!(keys.visible_screens().eq(pointer.visible_screens()));
        assert!(pointer.release_drag());
        assert!(keys.release_drag());
        assert_eq!(keys.front(), pointer.front());
        assert!(!keys.dragging());
        assert_eq!(keys.offset_y(), 0);
    }
    assert_eq!(keys.front(), Some(C));
    keys.begin_drag(0);
    keys.drag_to(50);
    assert!(keys.rotate_next());
    assert!(!keys.dragging());
    assert_eq!(keys.front(), Some(A));
    assert!(keys.rotate_previous());
    assert_eq!(keys.front(), Some(C));
    keys.resize_output(Rect::new(0, 0, 100, 81));
    keys.begin_drag(0);
    keys.drag_to(40);
    keys.release_drag();
    assert_eq!(keys.front(), Some(C));
}

#[test]
fn overlap_raise_move_and_focus_are_independent() {
    let mut l = stack();
    let top = |l: &Layout| l.hit_test(Point::new(-100, -30)).and_then(|h| h.window);
    assert!(l.add_window(A, X, FULL));
    assert_eq!(l.focused(), None);
    assert!(l.focus(X));
    assert!(l.add_window(A, Y, FULL));
    assert!(l.add_window(A, Z, FULL));
    assert_eq!(top(&l), Some(Z));
    assert!(l.raise(Y));
    assert_eq!(top(&l), Some(Y));
    assert_eq!(l.focused(), Some(X));
    assert!(l.focus(X));
    assert!(!l.focus(X));
    assert_eq!(top(&l), Some(X));
    assert!(l.move_window(X, Point::new(21, -7)));
    assert_eq!(l.window_rect(X), Some(Rect::new(21, -7, 100, 80)));
    assert_eq!(top(&l), Some(Y));
    assert!(l.set_window_rect(Y, Rect::new(0, 0, 10, 10)));
    assert_eq!(top(&l), Some(Z));
    assert_eq!(l.focused(), Some(X));
    assert!(l.remove_window(X));
    assert_eq!(l.focused(), None);
    assert!(!l.remove_window(X));
}

#[test]
fn revealed_windows_are_live_and_require_explicit_focus() {
    let mut l = stack();
    l.add_window(A, X, FULL);
    l.add_window(B, Y, FULL);
    l.focus(X);
    assert!(!l.focus(Y));
    l.begin_drag(0);
    l.drag_to(50);
    assert_eq!(l.focused(), Some(X));
    assert!(l.move_window(Y, Point::new(50, 0)));
    assert_eq!(
        l.hit_test(Point::new(-120, -50)).and_then(|h| h.window),
        None
    );
    assert!(l.focus(Y));
    assert_eq!(l.front(), Some(A));
    l.release_drag();
    assert_eq!(l.focused(), Some(Y));
    l.rotate_previous();
    assert_eq!(l.focused(), None);
    l.begin_drag(0);
    l.drag_to(20);
    l.focus(Y);
    l.cancel_drag();
    assert_eq!(l.focused(), None);
}

#[test]
fn removal_ends_only_affected_gestures_and_never_selects_a_successor() {
    let mut l = stack();
    l.add_window(A, X, FULL);
    l.add_window(B, Y, FULL);
    l.focus(X);
    l.begin_drag(0);
    l.drag_to(30);
    assert!(l.remove_screen(C));
    assert!(l.dragging());
    assert!(l.remove_screen(B));
    assert!(!l.dragging());
    assert_eq!(l.window_rect(Y), None);
    assert_eq!(l.focused(), Some(X));
    assert!(!l.begin_drag(0));
    assert!(!l.rotate_next());
    l.add_screen(B);
    assert!(l.add_window(B, Y, FULL));
    l.begin_drag(0);
    l.drag_to(30);
    assert!(l.remove_screen(A));
    assert_eq!(
        (l.front(), l.focused(), l.window_rect(X)),
        (Some(B), None, None)
    );
    assert!(!l.release_drag());
    assert!(l.remove_screen(B));
    assert_eq!(l.front(), None);
    assert!(!l.rotate_previous());
    assert_eq!(l.hit_test(Point::new(-100, -20)), None);
}

#[test]
fn resize_reclips_without_rewriting_window_geometry() {
    let mut l = stack();
    l.add_window(A, X, FULL);
    l.begin_drag(0);
    assert!(!l.resize_output(OUTPUT));
    assert!(l.dragging());
    assert!(l.resize_output(Rect::default()));
    assert!(!l.dragging());
    assert!(!l.begin_drag(0));
    assert!(l.visible_screens().next().is_none());
    assert!(!l.focus(X));
    let resized = Rect::new(30, -8, 10, 90);
    assert!(l.resize_output(resized));
    assert_eq!(
        l.visible_windows(A).next().map(|v| v.clip),
        Some(Rect::new(30, -8, 10, 80))
    );
    assert_eq!(l.window_rect(X), Some(FULL));
}

#[test]
fn duplicate_stale_and_invalid_requests_are_no_ops() {
    let mut l = stack();
    assert!(!l.add_screen(A));
    assert!(!l.add_window(ScreenId(42), X, FULL));
    assert!(l.add_window(A, X, FULL));
    assert!(!l.add_window(B, X, FULL));
    assert!(!l.add_window(B, Y, Rect::new(0, 0, -1, 10)));
    assert!(!l.set_window_rect(X, Rect::default()));
    assert_eq!(l.window_rect(X), Some(FULL));
    assert!(!l.remove_screen(ScreenId(42)));
    assert!(!l.move_window(Y, Point::default()));
    assert!(!l.raise(Z));
    assert!(!l.focus(Y));
    assert!(!l.clear_focus());
}

#[test]
fn extreme_coordinates_do_not_wrap() {
    let rect = Rect::new(i32::MAX - 2, 0, 10, 10);
    assert!(rect.contains(Point::new(i32::MAX, 0)));
    assert_eq!(
        rect.intersection(Rect::new(i32::MIN, 0, i32::MAX, 10)),
        None
    );
    let mut l = stack();
    l.resize_output(Rect::new(i32::MIN, 0, 20, i32::MAX));
    l.add_window(A, X, Rect::new(-10, 0, 20, 20));
    assert_eq!(
        l.hit_test(Point::new(i32::MIN, 0))
            .and_then(|h| h.window_local),
        Some(Point::new(10, 0))
    );
    l.begin_drag(i32::MIN);
    l.drag_to(i32::MAX);
    assert_eq!(l.offset_y(), i32::MAX);
    assert!(l.release_drag());
    assert_eq!(l.front(), Some(B));
}
