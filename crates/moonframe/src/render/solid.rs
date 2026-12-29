//! What a window on the desktop draws, so that clicks on the rest reach the
//! desktop under it (`window_flags`). A row or column is something to click
//! once it has a surface or an action of its own; any other element, always.
//! Other windows note nothing.

use {
    super::{Cx, Painter, Place},
    crate::color::ThemeColor as _,
    gpui_kit::{component::Theme, *},
    moonframe_core::{Node, Resolved, Scroll, Stack},
    std::{cell::RefCell, collections::HashMap, rc::Rc},
};

/// The boxes drawn in a window in its last frame.
type Boxes = Rc<RefCell<Vec<Bounds<Pixels>>>>;

thread_local! {
    /// The windows on the desktop.
    static WINDOWS: RefCell<HashMap<WindowId, Boxes>> = RefCell::new(HashMap::new());
}

/// Notes what the window `id` draws, until [`forget`].
pub(crate) fn note(id: WindowId) {
    WINDOWS.with_borrow_mut(|windows| {
        windows.entry(id).or_default();
    });
}

pub(crate) fn forget(id: WindowId) {
    WINDOWS.with_borrow_mut(|windows| windows.remove(&id));
}

pub(crate) fn is_noted(id: WindowId) -> bool {
    WINDOWS.with_borrow(|windows| windows.contains_key(&id))
}

/// Whether the window `id`, on the desktop, drew something at `position`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn is_at(id: WindowId, position: Point<Pixels>) -> bool {
    WINDOWS.with_borrow(|windows| {
        windows.get(&id).is_some_and(|boxes| {
            boxes
                .borrow()
                .iter()
                .any(|bounds| bounds.contains(&position))
        })
    })
}

/// Has all of `window` be something to click in this frame: a menu open
/// there closes on a click beside it.
pub(crate) fn fill(window: &Window) {
    let Some(boxes) = boxes(window.window_handle().window_id()) else {
        return;
    };
    boxes.borrow_mut().push(Bounds {
        origin: Point::default(),
        size: window.viewport_size(),
    });
}

/// Where the frame of the window `id` that starts now notes what it draws;
/// `None` for one that is not on the desktop.
pub(super) fn begin_frame(id: WindowId) -> Option<Notes> {
    let boxes = boxes(id)?;
    boxes.borrow_mut().clear();
    Some(Notes(boxes))
}

fn boxes(id: WindowId) -> Option<Boxes> {
    WINDOWS.with_borrow(|windows| windows.get(&id).cloned())
}

/// Where one frame notes what it draws.
#[derive(Clone)]
pub(super) struct Notes(Boxes);

impl Notes {
    /// `child`, noting its box as it is laid out.
    pub(super) fn noting(&self, child: AnyElement) -> AnyElement {
        Noting {
            child,
            boxes: self.0.clone(),
        }
        .into_any_element()
    }
}

impl<'w> Painter<'w, '_> {
    /// `node` drawn, its box noted in a window on the desktop.
    pub(super) fn draw_noted(&mut self, node: &'w Node, place: &Place<'w>, cx: Cx) -> AnyElement {
        let child = self.draw_lifted(node, place, cx);
        match &self.solid {
            Some(notes) if is_drawn(node) => notes.noting(child),
            _ => child,
        }
    }

    /// A popover's or an overlay's `sheet`, padding and all, its box noted
    /// in a window on the desktop.
    pub(super) fn noting_layer(&self, sheet: impl IntoElement) -> AnyElement {
        let sheet = sheet.into_any_element();
        match &self.solid {
            Some(notes) => notes.noting(sheet),
            None => sheet,
        }
    }
}

/// Whether `node` is something to click wherever it is: not what only lays
/// out others, which note their own boxes. A row or column says for itself
/// ([`has_surface`]).
pub(super) const fn is_drawn(node: &Node) -> bool {
    !matches!(
        node,
        Node::Stack(_)
            | Node::Spacer
            | Node::Region(_)
            | Node::Mount(_)
            | Node::Instance(_)
            | Node::Popover(_)
            | Node::Overlay(_)
    )
}

/// Whether `stack` is more than room around its children: it shows a
/// background, an edge or a shadow, or takes the pointer.
pub(super) fn has_surface(stack: &Stack, look: &Resolved, theme: &Theme) -> bool {
    let (style, frame) = (&look.base, &stack.frame);
    stack.action.is_some()
        || stack.drag
        || stack.pointer.is_some()
        || stack.extras.context.is_some()
        || stack.extras.tooltip.is_some()
        || frame.scroll != Scroll::No
        || frame.surface.is_some()
        || style.gradient.is_some()
        || style.shadow.is_some()
        || matches!(frame.border.or(style.border), Some(border) if border != moonframe_core::Border::None)
        || style
            .background
            .is_some_and(|color| color.hsla(theme).a > 0.)
}

struct Noting {
    child: AnyElement,
    boxes: Boxes,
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
        if !visible.is_empty() {
            self.boxes.borrow_mut().push(visible);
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
