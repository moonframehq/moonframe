//! How a split draws its panes: their sizes and dividers, and a pane sliding
//! or fading as it shows and hides.

use {
    super::{
        Cx, Draw, Painter, Place, Shown,
        styling::{FrameExt as _, LookExt as _, StyleExt as _},
    },
    crate::{color::ThemeColor, zoom},
    gpui_kit::{
        component::{ActiveTheme, ResizableState, h_resizable, resizable_panel, v_resizable},
        *,
    },
    moonframe_core::{Action, Direction, Part, Space, Split, TransitionKind},
};

/// The smallest a pane gets when a module gives a `max` and no `min`.
const PANE_MIN: f32 = 80.;
/// What a sliding pane with neither `size` nor `max` slides across.
const PANE_SLIDE: f32 = 240.;

/// A split handle with no hairline: panes meet with nothing between them,
/// and a pill shows only while the handle is hovered or dragged.
fn bare_handle() -> base::ResizeHandleRenderer {
    use base::ResizeHandleState;
    std::rc::Rc::new(|handle, _window, cx| {
        let (length, opacity) = match handle.state() {
            ResizeHandleState::Idle => return Some(div().into_any_element()),
            ResizeHandleState::Hovered => (px(20.), 0.35),
            ResizeHandleState::Pressed => (px(28.), 0.6),
            ResizeHandleState::Dragging => (px(44.), 0.9),
        };
        let pill = div()
            .flex_none()
            .rounded_full()
            .bg(cx.theme().muted_foreground)
            .opacity(opacity);
        let pill = match handle.axis() {
            Axis::Horizontal => pill.w(px(3.)).h(length),
            _ => pill.h(px(3.)).w(length),
        };
        Some(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(pill)
                .into_any_element(),
        )
    })
}

impl<'w> Draw<'w> for Split {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        // Each pane's look and how much of it shows, before the group: which
        // panes take space decides the group's key.
        let panes: Vec<_> = self
            .panes
            .iter()
            .enumerate()
            .map(|(index, pane)| {
                let place = place.child(index, Direction::Column);
                let look = painter.look(Part::Pane, &pane.look, false, &place);
                let shown = painter.shown(&place, pane.visible, look.base.transition.as_ref());
                (pane, place, look, shown)
            })
            .collect();
        // A group remembers its panes' sizes by key: a hidden pane as 0, and
        // a moving one as wherever it was when the move began. Keying it by
        // each pane's phase starts it afresh when one changes, so a pane
        // opens at its `size` once it has moved.
        let phases: String = panes
            .iter()
            .map(|(_, _, _, shown)| match shown {
                Shown::Settled(false) => '0',
                Shown::Settled(true) => '1',
                Shown::Moving(_) => 'm',
            })
            .collect();
        let key = format!(
            "{}#{phases}",
            self.id
                .clone()
                .unwrap_or_else(|| format!("{}:{}", place.owner, place.path)),
        );
        let group = match self.direction {
            Direction::Row => h_resizable(key.clone()),
            Direction::Column => v_resizable(key.clone()),
        };
        let look = if self.divider {
            component::resize_handle_appearance()
        } else {
            bare_handle()
        };
        let drawn = super::divider::Drawn {
            key,
            window: painter.window,
            layer: painter.layer,
            vertical: self.direction == Direction::Column,
            sizes: self.panes.iter().map(|pane| pane.size).collect(),
            resets: self.panes.iter().map(|pane| pane.reset).collect(),
            resized: self
                .resize
                .as_ref()
                .map(|action| std::rc::Rc::new(resized(action, place.owner, cx)) as _),
        };
        // A preview's split is looked at, not used: its dividers keep
        // nothing past the frame.
        let (group, measure) = if painter.preview {
            (group.with_handle_appearance(look), None)
        } else {
            let (group, measure) = super::divider::wire(group, drawn, look);
            (group, Some(measure))
        };
        // A pane sliding in or out is held at its size for the frame, so
        // where every other one is `fixed`, one of those takes the slack.
        let slack = panes
            .iter()
            .any(|(_, _, _, shown)| shown.moving().is_some())
            && !panes
                .iter()
                .any(|(pane, _, _, shown)| !pane.fixed && matches!(shown, Shown::Settled(true)));
        let group = panes
            .into_iter()
            .fold(group, |group, (pane, place, look, shown)| {
                let children = painter.faded(look.base.opacity, |painter| {
                    painter.children(&pane.children, &place, Direction::Column, cx)
                });
                let transition = look.base.transition;
                let theme = cx.theme();
                let mut panel = resizable_panel().visible(!shown.hidden());
                let gives = slack && pane.fixed;
                if let Some(size) = pane.size.filter(|_| !gives) {
                    panel = panel.size(zoom::px(size));
                }
                if pane.min.is_some() || pane.max.is_some() {
                    let min = zoom::px(pane.min.unwrap_or(PANE_MIN));
                    let max = pane.max.map_or(Pixels::MAX, zoom::px);
                    panel = panel.size_range(min..max);
                }
                if pane.fixed && !gives {
                    panel = panel.fixed();
                }
                let amount = shown.moving();
                let kind = transition.map(|transition| transition.kind);
                let slides = amount.is_some()
                    && matches!(
                        kind,
                        Some(TransitionKind::Slide | TransitionKind::SlideFade)
                    );
                if let Some(amount) = amount.filter(|_| slides) {
                    // The pane's size clamps to its range, so a range of one
                    // size sets it, whatever the group remembers.
                    let size = zoom::px(pane.size.or(pane.max).unwrap_or(PANE_SLIDE) * amount);
                    panel = panel.size_range(size..size);
                }
                let mut body = div()
                    .id(place.id())
                    .size_full()
                    .flex()
                    .look(&look, theme)
                    .edges(look.base.border, &look.base, theme)
                    .arranged(
                        &pane.frame,
                        &look.base,
                        Direction::Column,
                        (Space::Normal, Space::None),
                    );
                if let Some(surface) = pane.frame.surface {
                    body = body.bg(surface.hsla(theme));
                }
                if slides {
                    // What does not fit yet stays off its neighbours.
                    body = body.overflow_hidden();
                }
                if let Some(amount) = amount
                    && matches!(kind, Some(TransitionKind::Fade | TransitionKind::SlideFade))
                {
                    body = body.opacity(amount);
                }
                let drawn = children.len();
                let Some(handle) = painter.motion.frame_scroll(&place.path, pane.frame.scroll)
                else {
                    return group.child(panel.child(body.children(children)));
                };
                let reach = pane.reach_end.as_deref().and_then(|reach| {
                    super::reach_end::reader(
                        reach,
                        super::ends::axes(Direction::Column, &pane.frame),
                        &handle,
                        super::reach_end::ContentLength::Children(drawn),
                        super::reach_end::items(&pane.children, painter, place.owner),
                        painter,
                        &place,
                        cx,
                    )
                });
                let body = body
                    .children(children)
                    .scrollbars(
                        &pane.frame,
                        Direction::Column,
                        &handle,
                        place.part("scrollbar").id(),
                    )
                    .children(reach);
                group.child(panel.child(body))
            });
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .size_full()
            .relative()
            .child(group)
            .children(measure)
            .into_any_element()
    }
}

/// Sends a split's `resize` from `owner` with its panes' sizes, once the
/// user lets go of a divider.
fn resized(
    action: &Action,
    owner: &str,
    cx: Cx,
) -> impl Fn(&Entity<ResizableState>, &mut Window, &mut App) + 'static {
    let app = cx.entity().downgrade();
    let owner = owner.to_owned();
    let action = action.clone();
    move |state, window, cx| {
        let Action::Send { to, msg } = &action else {
            return;
        };
        let sizes = state
            .read(cx)
            .sizes()
            .iter()
            .map(|size| zoom::unscaled(*size));
        let action = Action::Send {
            to: to.clone(),
            msg: Split::resized(msg, sizes),
        };
        app.update(cx, |app, cx| app.dispatch(&owner, &action, window, cx))
            .ok();
    }
}
