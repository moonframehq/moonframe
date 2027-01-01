//! Defer only stateless, fixed-size row contents. The list still lays out
//! its full extent and owns its scroll, refill, range and end callbacks.
//! GPUI supplies the actual ancestor clip (including scroll) in prepaint.
use {
    super::{leaving, row},
    crate::{
        app::MoonframeApp,
        motion::Motion,
        render::{Cx, Draw, MAX_DRAWN, Painter, Place, ends},
    },
    gpui_kit::{component::ActiveTheme, *},
    moonframe_core::{Action, Data, Direction, Extras, List, Look, Node, RowHeights, Scroll},
};

// Bound both the walk and the variable-size payload copied into a frame.
// A node count alone doesn't bound a message, a class list or a text string.
const MAX_NODES: usize = 2048;
const MAX_BYTES: usize = 128 * 1024;

struct Budget {
    nodes: usize,
    bytes: usize,
}

impl Budget {
    fn spend(&mut self, bytes: usize) -> Option<()> {
        self.bytes = self.bytes.checked_sub(bytes)?;
        Some(())
    }

    fn plain(&mut self, look: &Look, extras: &Extras) -> Option<()> {
        if look.state.is_some() || look.style.shadow.is_some() || *extras != Extras::default() {
            return None;
        }
        self.spend(size_of_val(look.class.as_slice()))?;
        for name in &look.class {
            self.spend(name.len())?;
        }
        Some(())
    }

    fn visit(&mut self, node: &Node, root: bool) -> Option<()> {
        self.nodes = self.nodes.checked_sub(1)?;
        match node {
            // A nested stack can be a kept view or participate in keyed
            // motion. Only accept non-container leaves under the row.
            Node::Stack(s)
                if root
                    && s.keys.is_empty()
                    && !s.drag
                    && s.pointer.is_none()
                    && s.outside.is_none()
                    && s.ends.is_none()
                    && s.measure.is_none()
                    && s.scroll_to.is_none()
                    && s.fly.is_none()
                    && !s.frame.follow
                    && s.frame.scroll == Scroll::No
                    && s.frame.float.is_none()
                    && s.frame.area.is_none() =>
            {
                self.plain(&s.look, &s.extras)?;
                self.spend(size_of_val(s.slots.as_slice()))?;
                if let Some(key) = &s.key {
                    self.spend(key.len())?;
                }
                if let Some(action) = &s.action {
                    // No recursive message copies or provider-owned data.
                    let Action::Send {
                        to: None,
                        msg: Data::String(message),
                    } = action
                    else {
                        return None;
                    };
                    self.spend(message.len())?;
                }
                for child in &s.children {
                    self.visit(child, false)?;
                }
                Some(())
            },
            Node::Text(t)
                if t.syntax.is_none() && t.reason_display.is_none() && t.marks.is_empty() =>
            {
                self.plain(&t.look, &t.extras)?;
                self.spend(t.text.len())
            },
            Node::Icon(i) if !i.spin => self.plain(&i.look, &i.extras),
            Node::Spacer | Node::Divider => Some(()),
            _ => None,
        }
    }
}

/// Reserve every buffered node once, in traversal order. Leave the diagnostic
/// at MAX_DRAWN to ordinary drawing, including on partial preflight failure.
fn reserve(rows: &[Node], drawn: &mut usize) -> Option<usize> {
    let available = (MAX_DRAWN - 1).checked_sub(*drawn)?.min(MAX_NODES);
    let mut budget = Budget {
        nodes: available,
        bytes: MAX_BYTES,
    };
    for node in rows {
        budget.visit(node, true)?;
    }
    let cost = available - budget.nodes;
    *drawn += cost;
    Some(cost)
}

pub(super) fn defer(
    list: &List,
    painter: &mut Painter,
    place: &Place,
    cx: Cx,
) -> Option<AnyElement> {
    #[cfg(all(test, unix, feature = "markdown"))]
    if crate::e2e::list_viewport::eager() {
        return None;
    }
    let RowHeights::Same(height) = list.row_height else {
        return None;
    };
    // Avoid a snapshot for short buffers. Beyond 2^24 points single
    // precision no longer represents every integer row boundary.
    if list.rows.len() < super::OVERSCAN
        || height <= 0.
        || height.fract() != 0.
        || list.row_height.total(list.count) > (1 << 24) as f32
        || crate::zoom::scale() != 1.
        || painter.window.is_none()
        || painter.sink.is_some()
        // Those are found by the view's own nodes, which this copies.
        || painter.spots.may_be_in(list)
        || painter.preview
        || painter.in_drag
        || painter.in_kept
        || painter.root.is_some()
        || painter.resizing
        || !painter.outside.is_empty()
        || !painter.reveal.is_empty()
        || !painter.anchoring.is_empty()
    {
        return None;
    }
    let cost = reserve(&list.rows, &mut painter.drawn)?;
    // Even plain stacks clear old scroll targets and end requests. Do
    // this on the original motion state, including for clipped rows.
    for (offset, node) in list.rows.iter().enumerate() {
        if matches!(node, Node::Stack(_)) {
            let row = leaving::row_place(place, node, list.start + offset);
            painter.motion.stack_scroll(&row.path, Scroll::No, None);
            ends::not_asked(painter, &row);
        }
    }
    Some(
        Buffered {
            app: cx.entity(),
            owner: place.owner.to_owned(),
            path: place.path.clone(),
            parent: place.parent,
            start: list.start,
            height,
            cost,
            rows: list.rows.clone(),
        }
        .into_any_element(),
    )
}

/// Own the exact nodes we checked. A lookup by owner and list id could
/// substitute a different mounted list between traversal and prepaint.
#[derive(IntoElement)]
struct Buffered {
    app: Entity<MoonframeApp>,
    owner: String,
    path: String,
    parent: Direction,
    start: usize,
    height: f32,
    cost: usize,
    rows: Vec<Node>,
}

impl Buffered {
    fn build(&self, clip: Option<(Pixels, Pixels)>, window: &Window, cx: &mut App) -> Div {
        self.app.update(cx, |app, cx| {
            let place = Place {
                owner: &self.owner,
                path: self.path.clone(),
                parent: self.parent,
                index: 0,
                crumb: None,
            };
            let mut motion = Motion::default();
            let mut painter = Painter::new(
                &app.workspace,
                &mut motion,
                #[cfg(feature = "terminal")]
                &mut app.terminals,
                &app.inputs,
                None,
                cx.theme(),
            )
            .kept_in(window.window_handle().window_id());
            painter.drawn = MAX_DRAWN - 1 - self.cost;
            let mut rows = Vec::new();
            for (offset, node) in self.rows.iter().enumerate() {
                let index = self.start + offset;
                let top = index as f32 * self.height;
                if clip.is_some_and(|(first, end)| {
                    end <= first || px(top) >= end || px(top + self.height) <= first
                }) {
                    continue;
                }
                let child = node.draw(&mut painter, &leaving::row_place(&place, node, index), cx);
                rows.push(row(child, top, self.height));
            }
            debug_assert!(painter.drawn < MAX_DRAWN);
            debug_assert!(
                painter.focus_keys.is_empty()
                    && painter.key_layers.is_empty()
                    && !painter.animating
                    && !painter.tweening.get()
                    && painter.live_again.is_empty()
                    && painter.list_requests.is_empty()
            );
            #[cfg(all(test, unix, feature = "markdown"))]
            crate::e2e::list_viewport::record(self.rows.len(), rows.len(), clip.is_some());
            div().size_full().children(rows)
        })
    }
}

impl RenderOnce for Buffered {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The window first becomes available during layout. Build every
        // buffered row here when GPUI needs the complete accessibility tree.
        if window.is_a11y_active() || window.is_inspector_picking(cx) {
            return self.build(None, window, cx).absolute().into_any_element();
        }
        canvas(
            move |bounds, window, cx| {
                let mask = window.content_mask().bounds.intersect(&bounds);
                let clip = if mask.size.width <= px(0.) {
                    (px(0.), px(0.))
                } else {
                    (mask.top() - bounds.top(), mask.bottom() - bounds.top())
                };
                let mut root = self
                    .build(Some(clip), window, cx)
                    .relative()
                    .into_any_element();
                root.prepaint_as_root(
                    bounds.origin,
                    bounds.size.map(AvailableSpace::Definite),
                    window,
                    cx,
                );
                root
            },
            |_, mut root, window, cx| root.paint(window, cx),
        )
        .absolute()
        .size_full()
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_DRAWN, MAX_NODES, Node, reserve};

    #[test]
    fn reservations_are_atomic_and_leave_the_warning_to_eager_drawing() {
        let rows = [Node::Spacer, Node::Divider];
        let mut drawn = MAX_DRAWN - 4;
        assert_eq!(reserve(&rows, &mut drawn), Some(2));
        assert_eq!(reserve(&rows, &mut drawn), None);
        assert_eq!(drawn, MAX_DRAWN - 2);
        assert_eq!(reserve(&rows[..1], &mut drawn), Some(1));
        assert_eq!(reserve(&rows[..1], &mut drawn), None);
        assert_eq!(drawn, MAX_DRAWN - 1);
        let mut fresh = 5;
        assert_eq!(
            reserve(&vec![Node::Spacer; MAX_NODES + 1], &mut fresh),
            None
        );
        assert_eq!(fresh, 5);
    }
}
