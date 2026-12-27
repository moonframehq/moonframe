//! The pointer and the keys: a drag pans the map or moves the playhead, a
//! click picks a session, scrolling pans, a pinch or a scroll with the
//! command key zooms.

use {
    super::{AgentMapView, Camera, MapEvent, NEAR},
    gpui_kit::*,
};

/// Pixels a press travels to be a drag.
const SLOP: f32 = 3.0;
/// How near a bubble the pointer is over it.
const REACH: f32 = 8.0;

pub(super) enum Gesture {
    Pan {
        start: Point<Pixels>,
        camera: Camera,
        moved: bool,
    },
    Scrub,
}

pub(super) fn cursor(view: &AgentMapView) -> CursorStyle {
    match &view.gesture {
        Some(Gesture::Pan { moved: true, .. }) => CursorStyle::ClosedHand,
        _ if view.stage.hovered.is_some() => CursorStyle::PointingHand,
        _ => CursorStyle::OpenHand,
    }
}

/// The bubble nearest `at`, a window position, within reach.
fn hit(view: &AgentMapView, at: Point<Pixels>) -> Option<usize> {
    let origin = view.map.get().origin;
    let Camera { x, y, zoom } = view.stage.camera;
    let (wx, wy) = (
        x + f32::from(at.x - origin.x) / zoom,
        y + f32::from(at.y - origin.y) / zoom,
    );
    let moment = view.stage.moment();
    let mut near = (REACH / zoom, None);
    // Where each is drawn, which is on its way after another grouping.
    let part = view.stage.eased_by();
    for agent in 0..view.stage.layout.spots.len() {
        let Some(spot) = view.stage.spot(agent, part) else {
            continue;
        };
        let far = (spot.x - wx).hypot(spot.y - wy) - spot.r;
        if far < near.0 && crate::time::stand(&view.stage.board.agents[agent], moment).seen {
            near = (far, Some(agent));
        }
    }
    near.1
}

pub(super) fn down(
    view: &mut AgentMapView,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<AgentMapView>,
) {
    view.focus.focus(window, cx);
    cx.stop_propagation();
    view.gesture = Some(Gesture::Pan {
        start: event.position,
        camera: view.stage.camera,
        moved: false,
    });
}

pub(super) fn scrub(
    view: &mut AgentMapView,
    event: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<AgentMapView>,
) {
    view.focus.focus(window, cx);
    cx.stop_propagation();
    view.gesture = Some(Gesture::Scrub);
    seek(view, event.position, cx);
}

/// Puts the playhead under `at`; at the right end it is now.
fn seek(view: &mut AgentMapView, at: Point<Pixels>, cx: &mut Context<AgentMapView>) {
    let track = view.track.get();
    let (left, width) = super::scene::rail(track.size.width.into());
    let part = ((f32::from(at.x - track.origin.x) - left) / width.max(1.0)).clamp(0.0, 1.0);
    view.seek_to(part, cx);
}

pub(super) fn go(view: &mut AgentMapView, at: i64, cx: &mut Context<AgentMapView>) {
    let end = view.stage.now();
    let at = (at < end - NEAR * 1000).then(|| at.max(view.stage.start()));
    if view.stage.at != at {
        view.stage.at = at;
        if view.told.elapsed() >= super::TELL || at.is_none() {
            view.tell(cx);
        }
        cx.notify();
    }
}

fn dragged(view: &mut AgentMapView, event: &MouseMoveEvent, cx: &mut Context<AgentMapView>) {
    match &mut view.gesture {
        Some(Gesture::Pan {
            start,
            camera,
            moved,
        }) => {
            let (dx, dy) = (
                f32::from(event.position.x - start.x),
                f32::from(event.position.y - start.y),
            );
            if !*moved && dx.hypot(dy) < SLOP {
                return;
            }
            *moved = true;
            view.stage.camera = Camera {
                x: camera.x - dx / camera.zoom,
                y: camera.y - dy / camera.zoom,
                zoom: camera.zoom,
            };
            view.fitted = false;
            view.stage.hovered = None;
            cx.notify();
        },
        Some(Gesture::Scrub) => seek(view, event.position, cx),
        None => {},
    }
}

fn released(view: &mut AgentMapView, event: &MouseUpEvent, cx: &mut Context<AgentMapView>) {
    match view.gesture.take() {
        Some(Gesture::Pan { moved: false, .. }) => {
            let id = hit(view, event.position).map(|at| view.stage.board.agents[at].id.clone());
            if view.stage.selected != id {
                cx.emit(MapEvent::Selected(id.clone()));
                view.set_selected(id, cx);
            }
        },
        // The lists beside it catch up with where it was let go.
        Some(Gesture::Scrub) => view.tell(cx),
        _ => {},
    }
    cx.notify();
}

/// Carries a drag on outside the view too.
pub(super) fn listen_while_dragging(view: &Entity<AgentMapView>, window: &mut Window) {
    let moves = view.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble && moves.read(cx).gesture.is_some() {
            moves.update(cx, |view, cx| dragged(view, event, cx));
        }
    });
    let ups = view.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble && ups.read(cx).gesture.is_some() {
            ups.update(cx, |view, cx| released(view, event, cx));
        }
    });
}

pub(super) fn hover(
    view: &mut AgentMapView,
    event: &MouseMoveEvent,
    _: &mut Window,
    cx: &mut Context<AgentMapView>,
) {
    if view.gesture.is_some() || event.pressed_button.is_some() {
        return;
    }
    let over = hit(view, event.position);
    if view.stage.hovered != over {
        view.stage.hovered = over;
        view.pointer = event.position;
        cx.notify();
    }
}

pub(super) fn scroll(
    view: &mut AgentMapView,
    event: &ScrollEvent,
    _: &mut Window,
    cx: &mut Context<AgentMapView>,
) {
    cx.stop_propagation();
    let (dx, dy) = match event.delta {
        ScrollDelta::Pixels(by) => (f32::from(by.x), f32::from(by.y)),
        ScrollDelta::Lines(by) => (by.x * 20.0, by.y * 20.0),
    };
    if event.modifiers.platform || event.modifiers.control {
        view.zoom_at((dy * 0.004).exp(), local(view, event.position), cx);
    } else {
        view.stage.camera.x -= dx / view.stage.camera.zoom;
        view.stage.camera.y -= dy / view.stage.camera.zoom;
        view.fitted = false;
        view.stage.hovered = None;
        cx.notify();
    }
}

pub(super) fn pinch(
    view: &mut AgentMapView,
    event: &PinchEvent,
    _: &mut Window,
    cx: &mut Context<AgentMapView>,
) {
    cx.stop_propagation();
    view.zoom_at(1.0 + event.delta, local(view, event.position), cx);
}

fn local(view: &AgentMapView, at: Point<Pixels>) -> (f32, f32) {
    let origin = view.map.get().origin;
    (f32::from(at.x - origin.x), f32::from(at.y - origin.y))
}

pub(super) fn key(
    view: &mut AgentMapView,
    event: &KeyDownEvent,
    _: &mut Window,
    cx: &mut Context<AgentMapView>,
) {
    let far = if event.keystroke.modifiers.shift {
        7200
    } else {
        600
    } * 1000;
    let at = view.stage.at.unwrap_or_else(|| view.stage.now());
    match event.keystroke.key.as_str() {
        "left" => {
            view.stop(cx);
            // From now, a step back must leave what counts as now.
            go(view, at - far, cx);
            view.tell(cx);
        },
        "right" => {
            view.stop(cx);
            go(view, at + far, cx);
            view.tell(cx);
        },
        "home" => {
            view.stop(cx);
            go(view, view.stage.start(), cx);
            view.tell(cx);
        },
        "end" => view.live(cx),
        "space" => {
            let on = !view.stage.playing;
            view.play(on, cx);
            if on {
                cx.emit(MapEvent::Playing(true));
            }
        },
        "escape" if view.stage.selected.is_some() => {
            cx.emit(MapEvent::Selected(None));
            view.set_selected(None, cx);
        },
        "0" => view.fit(cx),
        "-" => view.zoom_by(1.0 / 1.4, cx),
        "=" | "+" => view.zoom_by(1.4, cx),
        _ => return,
    }
    cx.stop_propagation();
}
