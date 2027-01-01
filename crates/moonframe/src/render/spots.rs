//! Where the elements that agents go to are drawn. The few wanted are found
//! by their node, the very one the view holds, and wrapped to note their
//! place and bring themselves into view; with none wanted, nothing is.

use {
    super::{Painter, Place},
    crate::inspect,
    gpui_kit::*,
    moonframe_core::{List, Node},
    std::{cell::Cell, rc::Rc},
};

/// The most times one is scrolled into view: a layout that never settles is
/// left alone.
const MAX_SCROLLS: u32 = 8;

/// How much of what is around one comes into view with it.
const AROUND: Pixels = px(24.);

/// An element wanted, and where it was last drawn.
#[derive(Clone, Debug, Default)]
pub(crate) struct Spot(Rc<Noted>);

#[derive(Debug, Default)]
struct Noted {
    /// Whether it scrolls into view.
    reveals: bool,
    scrolls: Cell<u32>,
    found: Cell<Option<Found>>,
}

/// Where an element is drawn.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Found {
    /// The part of it that shows.
    pub(crate) visible: Bounds<Pixels>,
    pub(crate) corners: Corners<Pixels>,
    /// It was scrolled just now: the next frame has its place.
    pub(crate) moving: bool,
}

impl Spot {
    /// One that comes into view when it is scrolled away.
    pub(crate) fn revealed() -> Self {
        Self(Rc::new(Noted {
            reveals: true,
            ..Noted::default()
        }))
    }

    /// Notes that it is drawn at `bounds`, for one the host draws itself.
    #[cfg(feature = "connections")]
    pub(crate) fn put(&self, bounds: Bounds<Pixels>, corners: Corners<Pixels>) {
        self.0.found.set(Some(Found {
            visible: bounds,
            corners,
            moving: false,
        }));
    }

    /// Where the frame drew it; `None` where it did not.
    pub(crate) fn take(&self) -> Option<Found> {
        self.0.found.take()
    }
}

/// The nodes wanted in one frame, each compared by where it is in memory and
/// never read through.
#[derive(Default)]
pub(crate) struct Wanted {
    nodes: Vec<(*const Node, Spot)>,
    /// The lists they are in, as far as that is known.
    lists: Vec<*const List>,
    /// One may be in a list that is not among those.
    anywhere: bool,
}

impl Wanted {
    pub(crate) fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// `node`, which may be in any list.
    pub(crate) fn add(&mut self, node: &Node, spot: Spot) {
        self.nodes.push((std::ptr::from_ref(node), spot));
        self.anywhere = true;
    }

    /// `node`, which is in `lists` and no other.
    pub(crate) fn add_in(&mut self, node: &Node, spot: Spot, lists: &[&List]) {
        self.nodes.push((std::ptr::from_ref(node), spot));
        self.lists
            .extend(lists.iter().map(|list| std::ptr::from_ref(*list)));
    }

    /// Whether `list` has to draw its own rows, for one to be found there.
    pub(super) fn may_be_in(&self, list: &List) -> bool {
        self.anywhere || self.lists.iter().any(|one| std::ptr::eq(*one, list))
    }

    fn of(&self, node: &Node) -> Vec<Spot> {
        let nodes = self.nodes.iter();
        nodes
            .filter(|(wanted, _)| std::ptr::eq(*wanted, node))
            .map(|(_, spot)| spot.clone())
            .collect()
    }
}

/// What `node` draws with `draw`, noting its place where it is wanted.
pub(super) fn noted<'w, 'm>(
    painter: &mut Painter<'w, 'm>,
    node: &Node,
    place: &Place<'_>,
    draw: impl FnOnce(&mut Painter<'w, 'm>) -> AnyElement,
) -> AnyElement {
    let spots = painter.spots.of(node);
    if spots.is_empty() {
        return draw(painter);
    }
    let outer = painter.noting.replace(place.path.clone());
    let child = draw(painter);
    painter.noting = outer;
    let styled = painter.radii.borrow().get(&place.path).copied();
    Noting {
        child,
        corners: inspect::corners(node, styled, painter.theme.radius),
        spots,
        scrollers: painter.scrollers.clone(),
    }
    .into_any_element()
}

struct Noting {
    child: AnyElement,
    corners: Corners<Pixels>,
    spots: Vec<Spot>,
    /// What scrolls around it, outermost first.
    scrollers: Vec<ScrollHandle>,
}

impl Noting {
    /// Scrolls what is around `target` to show it. Whether anything moved.
    fn scroll(&self, mut target: Bounds<Pixels>) -> bool {
        let mut moved = false;
        for handle in self.scrollers.iter().rev() {
            let (view, offset) = (handle.bounds(), handle.offset());
            if view.size.is_zero() {
                continue;
            }
            let to = super::reveal::revealed(view, target, offset, handle.max_offset());
            let by = to - offset;
            if by.x.abs() > px(0.5) || by.y.abs() > px(0.5) {
                handle.set_offset(to);
                target = target + by;
                moved = true;
            }
        }
        moved
    }
}

impl Element for Noting {
    type PrepaintState = ();
    type RequestLayoutState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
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
        let visible = bounds.intersect(&window.content_mask().bounds);
        for spot in &self.spots {
            // Drawn twice, as a mod mounted twice is: the first that shows.
            let shown = |found: &Found| !found.visible.is_empty();
            if spot.0.found.get().as_ref().is_some_and(shown) {
                continue;
            }
            let moving = spot.0.reveals
                && visible.size != bounds.size
                && spot.0.scrolls.get() < MAX_SCROLLS
                && self.scroll(bounds.dilate(AROUND));
            if moving {
                spot.0.scrolls.set(spot.0.scrolls.get() + 1);
                window.refresh();
            }
            spot.0.found.set(Some(Found {
                visible,
                corners: self.corners,
                moving,
            }));
        }
        self.child.prepaint(window, cx);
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
        self.child.paint(window, cx);
    }
}
