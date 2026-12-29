//! Popovers: content floating beside an anchor, such as a dropdown's menu,
//! a context menu or a submenu. The content opens on the side the view asks
//! for, lined up with the edge it asks for, unless only the other side or
//! edge has room in the window; while open, a
//! click outside sends `dismiss`, and with `anchor_clicks` the anchor keeps
//! its own clicks.

use {
    super::{
        Backdrop, Cx, Draw, KeyLayer, POPOVER_BACKDROP, POPOVER_CONTENT, Painter, Place, confined,
        styling::{LookExt as _, StyleExt as _},
    },
    crate::motion::Room,
    gpui_kit::{component::ActiveTheme, *},
    moonframe_core::{Action, Anchor, Direction, Part, Popover, Side, TransitionKind},
    std::{cell::Cell, rc::Rc},
};

/// How far a popover's content travels as it slides in or out.
const POPOVER_SLIDE: f32 = 8.;

impl Backdrop<'_> {
    /// What takes the click, for the caller to spread over the window.
    pub(super) fn layer(self, id: impl Into<ElementId>, cx: Cx) -> Stateful<Div> {
        let action = Action::Send {
            to: self.to,
            msg: self.msg,
        };
        let owner = self.owner.to_owned();
        div().id(id).occlude().on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                this.dispatch(&owner, &action, window, cx)
            }),
        )
    }
}

/// A backdrop drawn from beside its popover's anchor, which a `fit` row may
/// leave out, and then neither is there.
#[derive(IntoElement)]
struct OverWindow(Stateful<Div>);

impl RenderOnce for OverWindow {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        // On the desktop too, a click beside the popover is for this.
        super::solid::fill(window);
        let viewport = window.viewport_size();
        anchored()
            .position(point(px(0.), px(0.)))
            .child(self.0.w(viewport.width).h(viewport.height))
    }
}

/// Notes that the popover around it is drawn this frame.
fn noted(shown: Rc<Cell<bool>>) -> impl IntoElement {
    canvas(move |_, _, _| shown.set(true), |_, (), _, _| {})
        .absolute()
        .size_full()
}

impl Painter<'_, '_> {
    /// Nested deferred paint must run after this sheet has painted its children.
    fn in_popover<R>(&mut self, draw: impl FnOnce(&mut Self) -> R) -> R {
        let outer = std::mem::replace(&mut self.popover_priority, self.layer + POPOVER_CONTENT);
        let content = self.lifted(draw);
        self.popover_priority = outer;
        content
    }
}

impl<'w> Draw<'w> for Popover {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        // Above the click-outside layer, the anchor takes its own clicks.
        let lifted = self.open && self.anchor_clicks && self.dismiss.is_some();
        let anchor = if lifted {
            painter.in_popover(|painter| painter.children(&self.anchor, place, Direction::Row, cx))
        } else {
            painter.children(&self.anchor, place, Direction::Row, cx)
        };
        let anchor: Vec<AnyElement> = if lifted {
            let priority = painter.layer + POPOVER_CONTENT;
            anchor
                .into_iter()
                .map(|element| {
                    confined::deferred(element)
                        .with_priority(priority)
                        .into_any_element()
                })
                .collect()
        } else {
            anchor
        };
        let mut container = div()
            .id(place.id())
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .children(anchor);
        let content_place = place.part("content");
        let look = painter.look(Part::Popover, &self.look, false, &content_place);
        let transition = look.base.transition;
        let shown = painter.shown(&content_place, self.open, transition.as_ref());
        if self.open {
            if let Some(msg) = &self.dismiss {
                let priority = painter.layer + POPOVER_BACKDROP;
                let backdrop = Backdrop {
                    priority,
                    owner: place.owner,
                    to: self.to.clone(),
                    msg: msg.clone(),
                };
                if painter.in_fit && !painter.preview {
                    let layer = backdrop.layer(place.part("backdrop").id(), cx);
                    container = container
                        .child(confined::deferred(OverWindow(layer)).with_priority(priority));
                } else {
                    painter.backdrops.push(backdrop);
                }
            }
            if !self.keys.is_empty() || self.dismiss.is_some() {
                let drawn = painter.in_fit.then(|| Rc::new(Cell::new(false)));
                container = container.children(drawn.clone().map(noted));
                painter.key_layers.push(KeyLayer {
                    priority: painter.layer + POPOVER_CONTENT,
                    owner: place.owner.to_owned(),
                    to: self.to.clone(),
                    keys: self.keys.clone(),
                    dismiss: self.dismiss.clone(),
                    modal: false,
                    shown: drawn,
                });
            }
        }
        if shown.hidden() {
            return container.into_any_element();
        }
        let room = painter.motion.room(&content_place.path);
        let side = if room.flipped.get() {
            opposite(self.side)
        } else {
            self.side
        };
        let align = if room.realigned.get() {
            other_edge(self.align)
        } else {
            self.align
        };
        let content = painter.in_popover(|painter| {
            self.content
                .draw(painter, &content_place.child(0, Direction::Column), cx)
        });
        let theme = cx.theme();
        let kind = transition.map(|transition| transition.kind);
        let moving = shown.moving();
        // Sliding starts it a little toward its anchor; it rises into place.
        let shift = match (moving, kind) {
            (Some(amount), Some(TransitionKind::Slide | TransitionKind::SlideFade)) => {
                POPOVER_SLIDE * (1.0 - amount)
            },
            _ => 0.0,
        };
        let mut sheet = div()
            .id(content_place.id())
            .absolute()
            .flex()
            .flex_col()
            .occlude()
            .look(&look, theme)
            .edges(look.base.border, &look.base, theme)
            .padded(&look.base.padding);
        sheet = match side {
            Side::Top => sheet.bottom_full().mb(crate::zoom::px(self.gap - shift)),
            Side::Bottom => sheet.top_full().mt(crate::zoom::px(self.gap - shift)),
            Side::Left => sheet.right_full().mr(crate::zoom::px(self.gap - shift)),
            Side::Right => sheet.left_full().ml(crate::zoom::px(self.gap - shift)),
        };
        // Above or below, it lines up with the anchor's left or right edge;
        // beside it, with its top or bottom.
        sheet = match (side, align) {
            (Side::Top | Side::Bottom, Anchor::Start) => sheet.left_0(),
            (Side::Top | Side::Bottom, Anchor::End) => sheet.right_0(),
            (Side::Left | Side::Right, Anchor::Start) => sheet.top_0(),
            (Side::Left | Side::Right, Anchor::End) => sheet.bottom_0(),
        };
        if let Some(width) = self.width {
            sheet = sheet.w(crate::zoom::px(width));
        }
        if let Some(gap) = look.base.gap {
            sheet = sheet.gap(crate::zoom::px(gap));
        }
        if let (Some(amount), Some(TransitionKind::Fade | TransitionKind::SlideFade)) =
            (moving, kind)
        {
            sheet = sheet.opacity(amount);
        }
        if !room.decided.get() {
            sheet = sheet.opacity(0.);
        }
        let sheet = sheet
            .child(content)
            .children(super::outside::recorder(painter))
            .child(crate::browser::cover())
            .child(measure_content(
                room.clone(),
                self.side,
                self.align,
                self.gap,
            ));
        let sheet = painter.noting_layer(sheet);
        container
            .child(measure_anchor(room))
            .child(confined::deferred(sheet).with_priority(painter.layer + POPOVER_CONTENT))
            .into_any_element()
    }
}

/// The side across the anchor from `side`.
fn opposite(side: Side) -> Side {
    match side {
        Side::Top => Side::Bottom,
        Side::Bottom => Side::Top,
        Side::Left => Side::Right,
        Side::Right => Side::Left,
    }
}

/// Whether content of `size` fits on `side` of `anchor`, `gap` away from
/// it, inside a window of `viewport`.
fn fits(
    side: Side,
    anchor: Bounds<Pixels>,
    size: Size<Pixels>,
    gap: f32,
    viewport: Size<Pixels>,
) -> bool {
    let gap = crate::zoom::px(gap);
    match side {
        Side::Top => anchor.top() - gap - size.height >= px(0.),
        Side::Bottom => anchor.bottom() + gap + size.height <= viewport.height,
        Side::Left => anchor.left() - gap - size.width >= px(0.),
        Side::Right => anchor.right() + gap + size.width <= viewport.width,
    }
}

fn other_edge(align: Anchor) -> Anchor {
    match align {
        Anchor::Start => Anchor::End,
        Anchor::End => Anchor::Start,
    }
}

/// Whether content of `size` on `side` of `anchor`, lined up with its
/// `align` edge, stays inside a window of `viewport` along that edge.
fn stays(
    side: Side,
    align: Anchor,
    anchor: Bounds<Pixels>,
    size: Size<Pixels>,
    viewport: Size<Pixels>,
) -> bool {
    match (side, align) {
        (Side::Top | Side::Bottom, Anchor::Start) => anchor.left() + size.width <= viewport.width,
        (Side::Top | Side::Bottom, Anchor::End) => anchor.right() - size.width >= px(0.),
        (Side::Left | Side::Right, Anchor::Start) => anchor.top() + size.height <= viewport.height,
        (Side::Left | Side::Right, Anchor::End) => anchor.bottom() - size.height >= px(0.),
    }
}

/// A layer over the anchor's box that records where it is in the window.
fn measure_anchor(room: Rc<Room>) -> impl IntoElement {
    canvas(
        move |bounds, _, _| room.anchor.set(Some(bounds)),
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}

/// A layer over the content's box: it opens on the side, and lines up with
/// the edge, asked for unless only the other has room. A change draws again
/// the next frame.
fn measure_content(room: Rc<Room>, side: Side, align: Anchor, gap: f32) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let Some(anchor) = room.anchor.get() else {
                return;
            };
            let area = confined::area(window);
            let viewport = area.size;
            // Where it is in the part of the window it may use.
            let anchor = Bounds {
                origin: anchor.origin - area.origin,
                size: anchor.size,
            };
            let flipped = !fits(side, anchor, bounds.size, gap, viewport)
                && fits(opposite(side), anchor, bounds.size, gap, viewport);
            let realigned = !stays(side, align, anchor, bounds.size, viewport)
                && stays(side, other_edge(align), anchor, bounds.size, viewport);
            if flipped != room.flipped.get()
                || realigned != room.realigned.get()
                || !room.decided.get()
            {
                room.flipped.set(flipped);
                room.realigned.set(realigned);
                room.decided.set(true);
                window.request_animation_frame();
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use {
        super::{fits, opposite, stays},
        gpui_kit::{Bounds, Pixels, point, px, size},
        moonframe_core::{Anchor, Side},
    };

    fn anchor(x: f32, y: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(100.), px(20.)))
    }

    #[test]
    fn content_opens_where_the_window_has_room() {
        let window = size(px(800.), px(600.));
        let menu = size(px(200.), px(150.));
        // Room on the right of an anchor in the middle; none at the edge.
        assert!(fits(Side::Right, anchor(300., 100.), menu, 8., window));
        assert!(!fits(Side::Right, anchor(600., 100.), menu, 8., window));
        assert!(fits(Side::Left, anchor(600., 100.), menu, 8., window));
        // Below near the bottom does not fit; above does.
        assert!(!fits(Side::Bottom, anchor(300., 500.), menu, 4., window));
        assert!(fits(Side::Top, anchor(300., 500.), menu, 4., window));
        assert_eq!(opposite(Side::Right), Side::Left);
        assert_eq!(opposite(Side::Top), Side::Bottom);
    }

    #[test]
    fn content_lines_up_with_the_edge_that_keeps_it_in_the_window() {
        let window = size(px(800.), px(600.));
        let menu = size(px(200.), px(150.));
        // Left edges lined up near the window's right edge run past it.
        assert!(stays(
            Side::Top,
            Anchor::Start,
            anchor(300., 500.),
            menu,
            window
        ));
        assert!(!stays(
            Side::Top,
            Anchor::Start,
            anchor(650., 500.),
            menu,
            window
        ));
        assert!(stays(
            Side::Top,
            Anchor::End,
            anchor(650., 500.),
            menu,
            window
        ));
        assert!(!stays(
            Side::Bottom,
            Anchor::End,
            anchor(20., 100.),
            menu,
            window
        ));
        // Beside its anchor, the same from top to bottom.
        assert!(!stays(
            Side::Right,
            Anchor::Start,
            anchor(300., 500.),
            menu,
            window
        ));
        assert!(stays(
            Side::Right,
            Anchor::End,
            anchor(300., 500.),
            menu,
            window
        ));
    }
}
