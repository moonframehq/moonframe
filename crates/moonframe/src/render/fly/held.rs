//! What flies while it is carried: the thing itself, under the pointer and
//! over everything. The pointer goes through it, so that what is under it
//! hears it come and takes it.

use {
    gpui_kit::{component::ActiveTheme as _, *},
    std::{cell::Cell, panic::Location, rc::Rc},
};

/// The corners of its shadow, and of the empty place it leaves.
const RADIUS: Pixels = px(10.);

/// `inner`, which has a shadow, and nothing in it to point at, once `held`
/// is set as it is placed.
pub(super) fn liftable(inner: AnyElement, held: Rc<Cell<bool>>) -> AnyElement {
    Liftable { inner, held }.into_any_element()
}

/// The place it was lifted from, faint, until it lands.
pub(super) fn left_behind(bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
    let color = cx.theme().foreground.opacity(0.06);
    window.paint_quad(fill(bounds, color).corner_radii(RADIUS));
}

struct Liftable {
    inner: AnyElement,
    held: Rc<Cell<bool>>,
}

impl Element for Liftable {
    type PrepaintState = Bounds<Pixels>;
    type RequestLayoutState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Bounds<Pixels> {
        if !self.held.get() {
            self.inner.prepaint(window, cx);
            return bounds;
        }
        // What is clicked is clipped as it was here, what shows as it is in
        // `paint`: a mask of nothing here leaves all of it to be seen.
        let nothing = ContentMask {
            bounds: Bounds::default(),
        };
        window.with_content_mask(Some(nothing), |window| self.inner.prepaint(window, cx));
        bounds
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        bounds: &mut Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.held.get() {
            self.inner.paint(window, cx);
            return;
        }
        let shadow = BoxShadow {
            color: hsla(0., 0., 0., 0.28),
            offset: point(px(0.), px(10.)),
            blur_radius: px(24.),
            spread_radius: px(-2.),
            inset: false,
        };
        window.paint_drop_shadows(*bounds, Corners::all(RADIUS), &[shadow]);
        self.inner.paint(window, cx);
    }
}
