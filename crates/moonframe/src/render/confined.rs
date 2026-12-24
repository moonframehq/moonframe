//! Keeps what a mod draws inside a part of a window the host shares with it,
//! such as a plugin's settings under the host's header. A popover or an
//! overlay is drawn after everything else and escapes its parents' clipping,
//! so each is clipped here again, for what shows and for what is clicked.

use {
    gpui_kit::{
        AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId,
        InspectorElementId, IntoElement, LayoutId, Pixels, Window, WindowId, point,
    },
    std::{cell::RefCell, collections::HashMap, panic::Location},
};

thread_local! {
    /// The part of each window its mods may draw in, where not all of it.
    static AREAS: RefCell<HashMap<WindowId, Bounds<Pixels>>> = RefCell::new(HashMap::new());
}

/// Where the mods in `window` may draw: all of it unless confined.
pub(super) fn area(window: &Window) -> Bounds<Pixels> {
    confined_to(window).unwrap_or_else(|| Bounds {
        origin: point(Pixels::ZERO, Pixels::ZERO),
        size: window.viewport_size(),
    })
}

fn confined_to(window: &Window) -> Option<Bounds<Pixels>> {
    AREAS.with_borrow(|areas| areas.get(&window.window_handle().window_id()).copied())
}

/// Lets mods draw in all of the window `id` again.
pub(crate) fn unconfine(id: WindowId) {
    AREAS.with_borrow_mut(|areas| areas.remove(&id));
}

/// `child`, a mod's view, with its layers kept within its own box for as
/// long as it is drawn, until [`unconfine`].
pub(crate) fn confine(child: AnyElement) -> Confined {
    Confined {
        child,
        sets_area: true,
    }
}

/// GPUI's `deferred`, for a layer of a mod's.
pub(super) fn deferred(child: impl IntoElement) -> gpui_kit::Deferred {
    gpui_kit::deferred(Confined {
        child: child.into_any_element(),
        sets_area: false,
    })
}

pub(crate) struct Confined {
    child: AnyElement,
    /// Its own box is the area, rather than one already set.
    sets_area: bool,
}

impl Element for Confined {
    type PrepaintState = ();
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
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.sets_area {
            let id = window.window_handle().window_id();
            let last = AREAS.with_borrow_mut(|areas| areas.insert(id, bounds));
            if last != Some(bounds) {
                // An overlay was sized before this was known.
                window.on_next_frame(|window, _| window.refresh());
            }
        }
        let mask = confined_to(window).map(|bounds| ContentMask { bounds });
        window.with_content_mask(mask, |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mask = confined_to(window).map(|bounds| ContentMask { bounds });
        window.with_content_mask(mask, |window| self.child.paint(window, cx));
    }
}
