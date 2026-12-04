//! Where a panel (`app:window` with `panel = true`) opens: just below the
//! pointer, its left edge at it, kept whole on the screen the pointer is
//! on; above the pointer when there is no room below.

use gpui_kit::*;

/// How far below the pointer a panel's top sits, so the pointer's tip
/// does not cover it.
const BELOW: f32 = 12.;

/// A panel of `size` placed below `pointer` within `screen` (the part of
/// it windows may use), both in GPUI's global coordinates.
pub(super) fn below(
    pointer: Point<Pixels>,
    size: Size<Pixels>,
    screen: Bounds<Pixels>,
) -> Bounds<Pixels> {
    let gap = px(BELOW);
    let fits_below = pointer.y + gap + size.height <= screen.bottom();
    let top = if fits_below {
        pointer.y + gap
    } else {
        pointer.y - gap - size.height
    };
    let clamp =
        |at: Pixels, length: Pixels, start: Pixels, end: Pixels| at.min(end - length).max(start);
    let origin = point(
        clamp(pointer.x, size.width, screen.left(), screen.right()),
        clamp(top, size.height, screen.top(), screen.bottom()),
    );
    Bounds::new(origin, size)
}

/// Where the pointer is on screen, in GPUI's global coordinates (from the
/// primary screen's top left), and the screen it is on.
pub(super) fn pointer(cx: &App) -> Option<(Point<Pixels>, std::rc::Rc<dyn PlatformDisplay>)> {
    let (x, y) = location()?;
    let primary = cx.primary_display()?;
    // AppKit counts up from the primary screen's bottom; GPUI down from
    // its top.
    let at = point(px(x as f32), primary.bounds().size.height - px(y as f32));
    let screen = cx
        .displays()
        .into_iter()
        .find(|display| display.bounds().contains(&at))
        .unwrap_or(primary);
    Some((at, screen))
}

/// The pointer's place as AppKit gives it.
#[cfg(target_os = "macos")]
fn location() -> Option<(f64, f64)> {
    let at = objc2_app_kit::NSEvent::mouseLocation();
    Some((at.x, at.y))
}

/// Elsewhere GPUI says only where the pointer is in a window of the app's:
/// the panel opens centred.
#[cfg(not(target_os = "macos"))]
fn location() -> Option<(f64, f64)> {
    None
}

#[cfg(test)]
mod tests {
    use {
        super::below,
        gpui_kit::{Bounds, Pixels, point, px, size},
    };

    fn screen() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(25.)), size(px(1440.), px(875.)))
    }

    #[test]
    fn a_panel_opens_just_below_the_pointer() {
        let placed = below(
            point(px(300.), px(200.)),
            size(px(400.), px(300.)),
            screen(),
        );
        assert_eq!(placed.origin, point(px(300.), px(212.)));
    }

    #[test]
    fn a_panel_stays_whole_on_its_screen() {
        let panel = size(px(400.), px(300.));
        // Near the right edge: moved left to fit.
        let placed = below(point(px(1300.), px(200.)), panel, screen());
        assert_eq!(placed.right(), px(1440.));
        // Near the bottom: above the pointer instead.
        let placed = below(point(px(300.), px(800.)), panel, screen());
        assert_eq!(placed.bottom(), px(788.));
        // Larger than the room either way: held to the screen's top.
        let tall = size(px(400.), px(860.));
        let placed = below(point(px(300.), px(500.)), tall, screen());
        assert_eq!(placed.top(), px(25.));
    }
}
