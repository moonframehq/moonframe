//! What a window on the desktop draws, so that clicks on the rest reach the
//! desktop under it (`window_flags`). A row or column is something to click
//! once it has a surface or an action of its own; any other element, always.
//! Other windows note nothing.

use {
    super::{Cx, Painter, Place},
    crate::color::ThemeColor as _,
    gpui_kit::{
        component::{ActiveTheme as _, Theme},
        *,
    },
    moonframe_core::{Node, Resolved, Scroll, Stack},
    std::{cell::RefCell, collections::HashMap, rc::Rc},
};

/// What a window drew in its last frame.
#[derive(Default)]
struct Drawn {
    boxes: Vec<Bounds<Pixels>>,
    /// The rows and columns that hear a click outside them (`outside`).
    outsides: Vec<(Bounds<Pixels>, Outside)>,
}

type Boxes = Rc<RefCell<Drawn>>;

/// Sends a row's or column's `outside`.
pub(crate) type Outside = Rc<dyn Fn(&mut Window, &mut App)>;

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
                .boxes
                .iter()
                .any(|bounds| bounds.contains(&position))
        })
    })
}

/// What hears a click pressed at `down` and let go at `up`, neither over
/// anything the window `id` drew: the window ignores the mouse there, so
/// GPUI does not tell its rows and columns of a click outside them.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn outsides(id: WindowId, down: Point<Pixels>, up: Point<Pixels>) -> Vec<Outside> {
    if is_at(id, down) || is_at(id, up) {
        return Vec::new();
    }
    let Some(boxes) = boxes(id) else {
        return Vec::new();
    };
    let drawn = boxes.borrow();
    (drawn.outsides.iter())
        .filter(|(bounds, _)| !bounds.contains(&down) && !bounds.contains(&up))
        .map(|(_, send)| send.clone())
        .collect()
}

/// Has all of `window` be something to click in this frame: a menu open
/// there closes on a click beside it.
pub(crate) fn fill(window: &Window) {
    let Some(boxes) = boxes(window.window_handle().window_id()) else {
        return;
    };
    boxes.borrow_mut().boxes.push(Bounds {
        origin: Point::default(),
        size: window.viewport_size(),
    });
}

/// Where the frame of the window `id` that starts now notes what it draws;
/// `None` for one that is not on the desktop.
pub(super) fn begin_frame(id: WindowId) -> Option<Notes> {
    let boxes = boxes(id)?;
    *boxes.borrow_mut() = Drawn::default();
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
        self.noted(child, true, None)
    }

    /// A `stack`'s `child`: its box if it is something to click, and its
    /// `outside`.
    pub(super) fn noting_stack(
        &self,
        child: AnyElement,
        stack: &Stack,
        look: &Resolved,
        place: &Place<'_>,
        cx: Cx,
    ) -> AnyElement {
        let solid = has_surface(stack, look, cx.theme());
        let outside = stack.outside.clone().map(|action| -> Outside {
            let (app, owner) = (cx.entity().downgrade(), place.owner.to_owned());
            Rc::new(move |window, cx| {
                let _ = app.update(cx, |app, cx| app.dispatch(&owner, &action, window, cx));
            })
        });
        if !solid && outside.is_none() {
            return child;
        }
        self.noted(child, solid, outside)
    }

    fn noted(&self, child: AnyElement, solid: bool, outside: Option<Outside>) -> AnyElement {
        Noting {
            child,
            solid,
            outside,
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
const fn is_drawn(node: &Node) -> bool {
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
fn has_surface(stack: &Stack, look: &Resolved, theme: &Theme) -> bool {
    let (style, frame) = (&look.base, &stack.frame);
    stack.action.is_some()
        || stack.drag
        || stack.pointer.is_some()
        || stack.extras.context.is_some()
        || stack.extras.copy.is_some()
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
    /// Its box is something to click.
    solid: bool,
    outside: Option<Outside>,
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
        let mut drawn = self.boxes.borrow_mut();
        if self.solid && !visible.is_empty() {
            drawn.boxes.push(visible);
        }
        if let Some(outside) = self.outside.take() {
            drawn.outsides.push((visible, outside));
        }
        // What is inside notes its own.
        drop(drawn);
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
