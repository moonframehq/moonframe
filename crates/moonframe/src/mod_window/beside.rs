//! Where the window of a mounted copy opens: beside the main window, so
//! both are in sight.

use {gpui_kit::*, std::rc::Rc};

/// Between the two windows, and how far over the main one it is put when
/// there is no room beside it.
const GAP: f32 = 12.;
const STEP: f32 = 32.;

/// The screen most of the main window is on, by its middle.
pub(super) fn screen(main: Bounds<Pixels>, cx: &App) -> Option<Rc<dyn PlatformDisplay>> {
    cx.displays()
        .into_iter()
        .find(|display| display.bounds().contains(&main.center()))
}

/// A window of `size` right of `main`, else left of it, whichever the
/// `visible` part of the screen has room for; else over it, as far to the
/// right and down as fits, leaving some of `main` in sight.
pub(super) fn place(
    main: Bounds<Pixels>,
    size: Size<Pixels>,
    visible: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let (gap, step) = (px(GAP), px(STEP));
    let right = main.right() + gap;
    let left = main.left() - gap - size.width;
    let lowest = (visible.bottom() - size.height).max(visible.top());
    let beside = |x| point(x, main.top().clamp(visible.top(), lowest));
    let origin = if right + size.width <= visible.right() {
        beside(right)
    } else if left >= visible.left() {
        beside(left)
    } else {
        let farthest = (visible.right() - size.width).max(visible.left());
        point(farthest, (main.top() + step).clamp(visible.top(), lowest))
    };
    Bounds { origin, size }
}

#[cfg(test)]
mod tests {
    use {
        super::place,
        gpui_kit::{Bounds, Pixels, point, px, size},
    };

    fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(height)),
        }
    }

    #[test]
    fn it_opens_where_there_is_room_beside_the_main_window() {
        let screen = at(0., 25., 2560., 1415.);
        let page = size(px(1000.), px(720.));
        // Right of it, level with it.
        assert_eq!(
            place(at(100., 200., 1180., 760.), page, screen),
            at(1292., 200., 1000., 720.)
        );
        // Else left of it, raised to stay on the screen.
        assert_eq!(
            place(at(1300., 900., 1180., 760.), page, screen),
            at(288., 720., 1000., 720.)
        );
    }

    #[test]
    fn without_room_it_leaves_the_main_window_in_sight() {
        let screen = at(0., 25., 1512., 900.);
        let page = size(px(1000.), px(720.));
        assert_eq!(
            place(at(100., 100., 1180., 760.), page, screen),
            at(512., 132., 1000., 720.)
        );
        // One larger than the screen starts at its corner.
        let huge = size(px(2000.), px(1200.));
        assert_eq!(
            place(at(100., 100., 1180., 760.), huge, screen).origin,
            screen.origin
        );
    }
}
