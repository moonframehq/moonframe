//! A row's or column's `carry` and `accept`: dragging things inside the
//! app. Dragging a row with `carry` lifts a box of its size (the
//! stylesheet's `carry` part) — or a compact chip when `carry_label` is
//! given — that follows the pointer while the row dims. One in a stack with
//! `fly` goes along with that itself, as `fly` draws it. A row with `accept`
//! hears it move over, leave, and drop, as GPUI's own drag and drop delivers
//! them. The innermost target under the pointer takes the drop.
//!
//! With `carry_on`, the drag is armed only while that modifier key is held
//! (such as `cmd` or `secondary`): an invisible capture shield over the
//! stack shows a grab cursor and intercepts drags over inner terminals,
//! inputs, or markdown without fighting unmodified text selection.

use {
    crate::{
        color::ThemeColor as _,
        render::{
            Cx, Painter, Place,
            pointer::{Sender, held, travel},
            styling::{LookExt as _, StyleExt as _},
        },
    },
    gpui_kit::{component::ActiveTheme as _, *},
    moonframe_core::{
        Border, CarryEndPhase, CarryPhase, Data, Held, Look, Part, Pointer, Resolved,
        entries::carries_to,
    },
    std::{
        cell::{Cell, RefCell},
        rc::Rc,
    },
};

mod files;
mod session;
mod target;

use {session::Hovers, target::Measured};

/// How faint a row is while it is carried.
const CARRIED: f32 = 0.4;
/// Moves over a target shorter than this, in pixels, are not sent.
const STILL: f32 = 2.0;
/// The box's corners when the stylesheet gives none.
const RADIUS: f32 = 8.0;
/// Maximum width of a `carry_label` chip.
const CHIP_MAX_WIDTH: f32 = 260.0;

/// What a drag carries: the mod's data, the mod that drew it, and the
/// place of the row it came from.
#[derive(Clone)]
struct Carried {
    data: Data,
    from: String,
    path: String,
    /// The window the drag was lifted from, so targets can detect cross-window drops.
    source_window: Rc<Cell<Option<WindowId>>>,
    /// Lives for the drag, rather than for one rendered target.
    visits: Rc<RefCell<Hovers<(WindowId, String), Visit>>>,
    /// Where to report `carry_end`, if the source asked for it.
    end: Option<End>,
}

#[derive(Clone)]
struct End {
    sender: Sender,
    pointer: Pointer,
    window: Option<WindowId>,
    /// Set once `on_drop` has delivered `CarryEndPhase::Drop`, so `Ghost`'s
    /// release does not send a second `Outside` / `Cancel` message.
    reported: Rc<Cell<bool>>,
}

#[derive(Clone)]
struct Visit {
    sender: Sender,
    pointer: Pointer,
    bounds: Bounds<Pixels>,
    at: Point<Pixels>,
}

impl Carried {
    fn finish(&self, winner: Option<&(WindowId, String)>, cx: &mut App) {
        let visits = self.visits.borrow_mut().finish(winner);
        for ((id, _), visit) in visits {
            let Some(window) = cx
                .windows()
                .into_iter()
                .find(|window| window.window_id() == id)
            else {
                continue;
            };
            let at = travel(visit.bounds, visit.at, visit.at);
            let (data, from) = (self.data.clone(), self.from.clone());
            let other_window = self.source_window.get().is_some_and(|source| source != id);
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    let modifiers = held(&window.modifiers());
                    if let Some(msg) = visit.pointer.accept_message(
                        CarryPhase::Leave,
                        &data,
                        &from,
                        &at,
                        modifiers,
                        other_window,
                    ) {
                        visit.sender.send(msg, window, cx);
                    }
                });
            });
        }
    }

    fn report_end(
        &self,
        phase: CarryEndPhase,
        at: Point<Pixels>,
        modifiers: Held,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(end) = &self.end else {
            return;
        };
        if end.reported.replace(true) {
            return;
        }
        let x = crate::zoom::unscaled(at.x);
        let y = crate::zoom::unscaled(at.y);
        if let Some(msg) = end
            .pointer
            .carry_end_message(phase, &self.data, x, y, modifiers)
        {
            end.sender.send(msg, window, cx);
        }
    }

    fn report_released(&self, cancelled: bool, cx: &mut App) {
        let Some(end) = self.end.clone() else {
            return;
        };
        if end.reported.replace(true) {
            return;
        }
        let phase = if cancelled {
            CarryEndPhase::Cancel
        } else {
            CarryEndPhase::Outside
        };
        let target = end
            .window
            .or_else(|| self.source_window.get())
            .and_then(|id| cx.windows().into_iter().find(|w| w.window_id() == id))
            .or_else(|| cx.windows().into_iter().next());
        let Some(window) = target else {
            return;
        };
        let data = self.data.clone();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let pos = window.mouse_position();
                let modifiers = held(&window.modifiers());
                let x = crate::zoom::unscaled(pos.x);
                let y = crate::zoom::unscaled(pos.y);
                if let Some(msg) = end.pointer.carry_end_message(phase, &data, x, y, modifiers) {
                    end.sender.send(msg, window, cx);
                }
            });
        });
    }
}

thread_local! {
    /// The row being carried, to draw it faint or under the pointer.
    static CARRYING: RefCell<Option<Carrying>> = const { RefCell::new(None) };
    /// Set by Escape right before `stop_active_drag`, so `Ghost`'s release
    /// distinguishes cancellation from an outside drop.
    static CANCELLED: Cell<bool> = const { Cell::new(false) };
}

struct Carrying {
    path: String,
    /// The stack that flies it is in, which follows the pointer with it, and
    /// where that lifted it.
    flier: Option<Rc<str>>,
    lifted_at: Point<Pixels>,
}

/// Where the pointer lifted the stack that flies under `key`, while it
/// carries it.
pub(super) fn lifted(key: &str, cx: &App) -> Option<Point<Pixels>> {
    if !cx.has_active_drag() {
        return None;
    }
    CARRYING.with_borrow(|carrying| {
        let carrying = carrying.as_ref()?;
        (carrying.flier.as_deref()? == key).then_some(carrying.lifted_at)
    })
}

/// Marks the active carried drag as cancelled by Escape before GPUI drops it.
pub(crate) fn cancel() {
    CANCELLED.set(true);
}

/// What follows the pointer: a compact labeled chip when `carry_label` is
/// set, else a box of the carried row's size in the `carry` look.
struct Ghost {
    /// The row itself is under the pointer, in the window it is from.
    flies: bool,
    size: Size<Pixels>,
    offset: Point<Pixels>,
    label: Option<SharedString>,
    look: Resolved,
    carried: Carried,
}

impl Render for Ghost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let source = self.carried.source_window.get();
        if self.flies && source == Some(window.window_handle().window_id()) {
            return Empty.into_any_element();
        }
        let theme = cx.theme();
        let base = &self.look.base;
        if let Some(label) = &self.label {
            // GPUI places the drag view at `mouse_position - cursor_offset`;
            // offset the compact chip back to the pointer so dragging from
            // anywhere inside a large pane keeps the chip right under it.
            let mut chip = div()
                .relative()
                .left(self.offset.x + px(12.))
                .top(self.offset.y + px(12.))
                .flex()
                .items_center()
                .px_2p5()
                .py_1()
                .max_w(px(CHIP_MAX_WIDTH))
                .rounded(px(RADIUS))
                .bg(theme.popover.opacity(0.95))
                .border_color(theme.primary)
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.popover_foreground)
                .shadow_lg()
                .truncate()
                .child(label.clone());
            if self.carried.data.get("file_drag").and_then(Data::as_bool) == Some(true)
                && let Some(app) = self
                    .carried
                    .end
                    .as_ref()
                    .and_then(|end| end.sender.app.upgrade())
                && let Some(action) = app
                    .read(cx)
                    .workspace
                    .host_value("fs")
                    .and_then(|fs| fs.get("hover"))
                    .and_then(|h| h.get("action"))
                    .and_then(Data::as_str)
            {
                chip = chip
                    .gap_2()
                    .child(div().text_color(theme.primary).child(action.to_owned()));
            }
            if let Some(color) = base.border_color {
                chip = chip.border_color(color.hsla(theme));
            }
            return chip
                .look(&self.look, theme)
                .edges(base.border.or(Some(Border::All)), base, theme)
                .into_any_element();
        }
        let mut ghost = div()
            .w(self.size.width)
            .h(self.size.height)
            .rounded(px(RADIUS))
            .bg(theme.popover.opacity(0.9))
            .border_color(theme.primary)
            .shadow_lg();
        if let Some(color) = base.border_color {
            ghost = ghost.border_color(color.hsla(theme));
        }
        ghost
            .look(&self.look, theme)
            .edges(base.border.or(Some(Border::All)), base, theme)
            .into_any_element()
    }
}

/// `element` with `pointer`'s `carry` and `accept`.
pub(super) fn attach(
    mut element: Stateful<Div>,
    pointer: &Pointer,
    painter: &Painter<'_, '_>,
    place: &Place<'_>,
    cx: Cx,
) -> AnyElement {
    if pointer.carry.is_none() && pointer.accept.is_none() {
        return element.into_any_element();
    }
    let measured = Measured::state();
    if let Some(data) = &pointer.carry {
        element = carry(element, data, pointer, &measured, painter, place, cx);
    }
    if pointer.accept.is_some() {
        element = accept(element, pointer, &measured, place, cx);
    }
    Measured::new(element, measured).into_any_element()
}

/// A press that moves a few pixels lifts the row; while it is carried the
/// row stays in place, faint. When `carry_on` is set, an invisible shield
/// arms the drag only while that modifier is held and no drag is active.
fn carry(
    mut element: Stateful<Div>,
    data: &Data,
    pointer: &Pointer,
    measured: &Rc<RefCell<Option<Hitbox>>>,
    painter: &Painter<'_, '_>,
    place: &Place<'_>,
    cx: Cx,
) -> Stateful<Div> {
    // A chip stands for what it carries, which then stays where it is.
    let flier = painter
        .flier
        .clone()
        .filter(|_| pointer.carry_label.is_none());
    let lifted = flier.is_none()
        && cx.has_active_drag()
        && CARRYING.with_borrow(|carrying| {
            carrying
                .as_ref()
                .is_some_and(|carrying| carrying.path == place.path)
        });
    let gated = pointer.carry_on.is_some();
    let armed = pointer
        .carry_on
        .is_none_or(|modifier| modifier.held(painter.workspace.modifiers()));
    if !armed {
        return if lifted {
            element.opacity(CARRIED)
        } else {
            element
        };
    }
    let measured = measured.clone();
    let look = painter.look(Part::Carry, &Look::default(), false, place);
    let label = pointer.carry_label.clone().map(SharedString::from);
    let end = pointer.carry_end.is_some().then(|| End {
        sender: Sender {
            app: cx.entity().downgrade(),
            owner: place.owner.to_owned(),
            to: pointer.to.clone(),
        },
        pointer: pointer.clone(),
        window: painter.window,
        reported: Rc::new(Cell::new(false)),
    });
    let carried = Carried {
        data: data.clone(),
        from: place.owner.to_owned(),
        path: place.path.clone(),
        source_window: Rc::new(Cell::new(painter.window)),
        visits: Rc::new(RefCell::new(Hovers::default())),
        end,
    };
    let app = cx.entity().downgrade();
    let start =
        move |carried: &Carried, offset: Point<Pixels>, window: &mut Window, cx: &mut App| {
            CANCELLED.set(false);
            CARRYING.set(Some(Carrying {
                path: carried.path.clone(),
                flier: flier.clone(),
                lifted_at: window.mouse_position(),
            }));
            carried
                .source_window
                .set(Some(window.window_handle().window_id()));
            cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
            // Notify the app so even a cached/replayed `MainWindow` drops
            // `carry-shield` overlays and dims the carried pane on frame 1.
            let start_app = app.clone();
            cx.defer(move |cx| {
                let _ = start_app.update(cx, |_, cx| cx.notify());
            });
            let size = measured
                .borrow()
                .as_ref()
                .map(|hitbox| hitbox.bounds.size)
                .unwrap_or_default();
            let look = look.clone();
            let label = label.clone();
            let release_app = app.clone();
            cx.new(|cx| {
                // Releasing the native drag also covers cancellation and
                // dropping outside every accepting element.
                cx.on_release(move |ghost: &mut Ghost, cx| {
                    let cancelled = CANCELLED.replace(false);
                    ghost.carried.finish(None, cx);
                    ghost.carried.report_released(cancelled, cx);
                    CARRYING.set(None);
                    let app = release_app.clone();
                    cx.defer(move |cx| {
                        let _ = app.update(cx, |_, cx| cx.notify());
                    });
                })
                .detach();
                Ghost {
                    flies: flier.is_some(),
                    size,
                    offset,
                    label,
                    look,
                    carried: carried.clone(),
                }
            })
        };
    if gated {
        // While a drag is already in flight, drop the capture shield so
        // `accept` targets across all panes remain unoccluded.
        if !cx.has_active_drag() {
            let shield = div()
                .id((place.id(), "carry-shield"))
                .absolute()
                .inset_0()
                .occlude()
                .cursor_grab()
                .on_drag(carried, start);
            element = element.relative().child(shield);
        }
    } else {
        // A carried item inside a `drag = true` title bar (such as a tab)
        // covers the drag area so dragging it lifts the item rather than
        // moving the window.
        if painter.in_drag {
            element = element.occlude();
        }
        // A received mod's drag stays in the window: no file leaves it.
        let export = carried.data.get("file_drag").and_then(Data::as_bool) == Some(true)
            && !moonframe_core::entries::is_received(place.owner);
        element = element.on_drag(carried, start);
        if export {
            let source = cx.entity().downgrade();
            element = element.external_drag_payload(move |drag: &Carried, _, cx| {
                let app = source.upgrade()?;
                files::payload(&app.read(cx).workspace, &drag.from, &drag.data)
            });
        }
    }
    if lifted {
        element.opacity(CARRIED)
    } else {
        element
    }
}

/// Sends `accept` as something carried moves over the row, leaves it, and
/// is dropped on it.
fn accept(
    element: Stateful<Div>,
    pointer: &Pointer,
    measured: &Rc<RefCell<Option<Hitbox>>>,
    place: &Place<'_>,
    cx: Cx,
) -> Stateful<Div> {
    let sender = Sender {
        app: cx.entity().downgrade(),
        owner: place.owner.to_owned(),
        to: pointer.to.clone(),
    };
    // The app opens folders and picks where files go for this hover, so a
    // received window, whose sends reach only itself, never drives it.
    #[cfg(all(feature = "fs", target_os = "macos"))]
    let element = if sender.to.as_deref().unwrap_or(&sender.owner) == "browser"
        && !moonframe_core::entries::is_received(&sender.owner)
        && let Some(folder) = pointer
            .drop
            .as_ref()
            .and_then(|msg| msg.get("drop_into"))
            .and_then(Data::as_str)
    {
        let folder = folder.to_owned();
        let target = measured.clone();
        let app = sender.app.clone();
        element.on_drag_move::<ExternalPaths>(move |_, window, cx| {
            let over = target
                .borrow()
                .as_ref()
                .is_some_and(|hitbox| hitbox.is_hovered(window));
            let _ = app.update(cx, |app, cx| app.file_hover(&folder, over, window, cx));
        })
    } else {
        element
    };
    let (moved, moving, mover) = (pointer.clone(), measured.clone(), sender.clone());
    let (owner, dropped_owner) = (place.owner.to_owned(), place.owner.to_owned());
    let (path, dropped_path) = (place.path.clone(), place.path.clone());
    let dropped = pointer.clone();
    let measured = measured.clone();
    element
        .on_drag_move::<Carried>(move |event, window, cx| {
            let Some(hitbox) = moving.borrow().clone() else {
                return;
            };
            let at = event.event.position;
            let modifiers = held(&event.event.modifiers);
            let carried = event.drag(cx);
            if !carries_to(&carried.from, &owner) {
                return;
            }
            let key = (window.window_handle().window_id(), path.clone());
            let visit = Visit {
                sender: mover.clone(),
                pointer: moved.clone(),
                bounds: hitbox.bounds,
                at,
            };
            let phase = if hitbox.is_hovered(window) {
                if !carried.visits.borrow_mut().over(key, at, visit) {
                    return;
                }
                CarryPhase::Over
            } else if carried.visits.borrow_mut().leave(&key).is_some() {
                CarryPhase::Leave
            } else {
                return;
            };
            let (data, from) = (carried.data.clone(), carried.from.clone());
            let other_window = carried
                .source_window
                .get()
                .is_some_and(|source| source != window.window_handle().window_id());
            let at = travel(hitbox.bounds, at, at);
            if let Some(msg) =
                moved.accept_message(phase, &data, &from, &at, modifiers, other_window)
            {
                mover.send(msg, window, cx);
            }
        })
        .on_drop::<Carried>(move |carried, window, cx| {
            if !carries_to(&carried.from, &dropped_owner) {
                return;
            }
            let Some(hitbox) = measured.borrow().clone() else {
                return;
            };
            let key = (window.window_handle().window_id(), dropped_path.clone());
            carried.finish(Some(&key), cx);
            CARRYING.set(None);
            let now = window.mouse_position();
            let modifiers = held(&window.modifiers());
            let other_window = carried
                .source_window
                .get()
                .is_some_and(|source| source != window.window_handle().window_id());
            let at = travel(hitbox.bounds, now, now);
            if let Some(msg) = dropped.accept_message(
                CarryPhase::Drop,
                &carried.data,
                &carried.from,
                &at,
                modifiers,
                other_window,
            ) {
                sender.send(msg, window, cx);
            } else {
                let app = sender.app.clone();
                cx.defer(move |cx| {
                    let _ = app.update(cx, |_, cx| cx.notify());
                });
            }
            carried.report_end(CarryEndPhase::Drop, now, modifiers, window, cx);
        })
}
