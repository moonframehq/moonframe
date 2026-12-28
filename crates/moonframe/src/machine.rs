//! `ui.machine`: a Sheprd virtual machine's screen, live. The elements
//! drawn are kept here, on the main thread, by window and path: each frame
//! notes which of them it painted on screen, and only a machine some
//! element shows is captured (see [`capture`]). A worker's news wakes only
//! the views showing that machine. With `control`, the pointer, the wheel
//! and keys go to the guest through [`control`]; what is queued for it is
//! dropped once no element on screen controls it.

// keep-sorted start
mod capture;
mod command;
mod control;
mod decode;
mod geometry;
// keep-sorted end

pub(crate) use {
    capture::{Snapshot, Status},
    command::Target,
    geometry::{NOTCH, placed},
};

use {
    crate::app::MoonframeApp,
    capture::Shown,
    command::Act,
    futures::{StreamExt as _, channel::mpsc::UnboundedSender},
    geometry::{Drawn, Held, Press},
    gpui_kit::*,
    moonframe_core::MachineFit,
    std::{
        cell::RefCell,
        collections::{HashMap, HashSet, VecDeque},
        sync::Arc,
    },
};

/// Pictures kept after a newer one replaced them, as the GPU may still be
/// drawing them.
const OLD_PICTURES: usize = 2;
/// Pointer travel, in pixels, past which a press and release is a drag.
const DRAG: f32 = 4.;

/// What a worker tells the main thread.
pub(crate) enum Event {
    // keep-sorted start
    /// A new frame or state: the views showing it draw again.
    Changed(Target),
    /// No element shows it any more and its worker ended, letting go of
    /// its frame: its pictures go, unless a worker runs for it again.
    Stopped(Target),
    // keep-sorted end
}

/// What an element is drawn with, as its view says now.
pub(crate) struct Setup {
    pub(crate) window: WindowId,
    pub(crate) target: Target,
    pub(crate) fps: f32,
    /// The view to notify: its live view, else the app.
    pub(crate) entity: EntityId,
    pub(crate) control: bool,
    pub(crate) fit: MachineFit,
    /// The overlay layer it is drawn in, 0 for the window itself: only
    /// screens in the topmost modal layer hear keys while it is open.
    pub(crate) layer: usize,
}

/// A press on the guest's screen, until it is released.
#[derive(Clone, Copy)]
struct Pressed {
    right: bool,
    at: Point<Pixels>,
    guest: (u32, u32),
}

/// A `ui.machine` drawn in some window.
struct Element {
    setup: Setup,
    focus: FocusHandle,
    /// The window's sweep it was last painted in.
    swept: u64,
    /// Some of it was on screen when last painted.
    visible: bool,
    bounds: Bounds<Pixels>,
    /// The display's pixels to one of the window's.
    scale: f32,
    /// The guest's screen size it was last painted with.
    screen: (u32, u32),
    /// What its mod was last told of the stream.
    told: Option<Told>,
    pressed: Option<Pressed>,
    /// Scrolling not yet worth a notch, across and down.
    scrolled: (f32, f32),
}

/// A stream's state, as an element's `state` message tells it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Told {
    pub(crate) status: Status,
    pub(crate) size: (u32, u32),
}

/// The pictures of a machine the windows have drawn.
#[derive(Default)]
struct Pictures {
    current: Option<Arc<RenderImage>>,
    old: VecDeque<Arc<RenderImage>>,
}

#[derive(Default)]
struct State {
    elements: HashMap<String, Element>,
    sweeps: HashMap<WindowId, u64>,
    pictures: HashMap<Target, Pictures>,
    events: Option<UnboundedSender<Event>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Starts hearing workers, once: what they say wakes the views showing
/// their machine.
pub(crate) fn listen(cx: &Context<MoonframeApp>) {
    let open = STATE.with_borrow(|state| state.events.as_ref().is_some_and(|e| !e.is_closed()));
    if open {
        return;
    }
    let (sender, mut events) = futures::channel::mpsc::unbounded::<Event>();
    STATE.with_borrow_mut(|state| state.events = Some(sender));
    cx.spawn(async move |_, cx| {
        while let Some(event) = events.next().await {
            cx.update(|cx| match event {
                Event::Changed(target) => {
                    let views: HashSet<EntityId> = STATE.with_borrow(|state| {
                        state
                            .elements
                            .values()
                            .filter(|element| element.setup.target == target)
                            .map(|element| element.setup.entity)
                            .collect()
                    });
                    for view in views {
                        cx.notify(view);
                    }
                },
                Event::Stopped(target) => {
                    if capture::running(&target) {
                        return;
                    }
                    let gone = STATE.with_borrow_mut(|state| state.pictures.remove(&target));
                    for picture in gone
                        .into_iter()
                        .flat_map(|p| p.old.into_iter().chain(p.current))
                    {
                        cx.drop_image(picture, None);
                    }
                    // A slot opened, or a machine that gave its up has
                    // rested: screens in sight that were refused one (see
                    // `capture::MOST_SHOWN`) ask again as they draw.
                    let waiting: HashSet<EntityId> = STATE.with_borrow(|state| {
                        state
                            .elements
                            .values()
                            .filter(|element| {
                                element.visible && !capture::running(&element.setup.target)
                            })
                            .map(|element| element.setup.entity)
                            .collect()
                    });
                    for view in waiting {
                        cx.notify(view);
                    }
                },
            });
        }
    })
    .detach();
}

/// Notes the element `key` as its view draws it; its focus, kept across
/// frames.
pub(crate) fn drawn(key: &str, setup: Setup, cx: &App) -> FocusHandle {
    STATE.with_borrow_mut(|state| {
        if let Some(element) = state.elements.get_mut(key) {
            let was = element.setup.control.then(|| element.setup.target.clone());
            // Another machine: its mod hears its state afresh, even one the
            // same as the last machine's.
            if element.setup.target != setup.target {
                element.told = None;
            }
            element.setup = setup;
            let focus = element.focus.clone();
            let still = element.setup.control.then_some(&element.setup.target);
            if let Some(was) = was
                && still != Some(&was)
            {
                state.release(&was);
            }
            return focus;
        }
        let focus = cx.focus_handle();
        state.elements.insert(key.to_owned(), Element {
            setup,
            focus: focus.clone(),
            swept: 0,
            visible: false,
            bounds: Bounds::default(),
            scale: 1.,
            screen: (0, 0),
            told: None,
            pressed: None,
            scrolled: (0., 0.),
        });
        focus
    })
}

/// Notes the element `key` painted at `bounds`, `visible` or not, on a
/// display of that `scale`, and gives what to draw, and what its mod is to
/// be told if that changed.
pub(crate) fn painted(
    key: &str,
    bounds: Bounds<Pixels>,
    scale: f32,
    visible: bool,
) -> Option<(Snapshot, Option<Told>)> {
    let (target, shown, events) = STATE.with_borrow_mut(|state| {
        let window = state.elements.get(key)?.setup.window;
        let sweep = state.sweeps.get(&window).copied().unwrap_or_default();
        let element = state.elements.get_mut(key)?;
        element.swept = sweep;
        let controlled = element.visible && element.setup.control;
        element.visible = visible;
        element.bounds = bounds;
        element.scale = scale;
        let target = element.setup.target.clone();
        if controlled && !visible {
            state.release(&target);
        }
        let shown = state.shown(&target);
        Some((target, shown, state.events.clone()?))
    })?;
    let snapshot = capture::show(&target, shown, &events);
    let told = Told {
        status: snapshot.status.clone(),
        size: snapshot.size,
    };
    let news = STATE.with_borrow_mut(|state| {
        let element = state.elements.get_mut(key)?;
        element.screen = snapshot.size;
        (element.told.as_ref() != Some(&told)).then(|| {
            element.told = Some(told.clone());
            told
        })
    });
    Some((snapshot, news))
}

impl State {
    /// How the visible elements showing `target` do; `None` when none
    /// shows it.
    fn shown(&self, target: &Target) -> Option<Shown> {
        let mut shown: Option<Shown> = None;
        for element in self.elements.values() {
            if !element.visible || element.setup.target != *target {
                continue;
            }
            let shown = shown.get_or_insert_with(|| Shown {
                fps: element.setup.fps,
                boxes: Vec::new(),
            });
            shown.fps = shown.fps.max(element.setup.fps);
            let size = element.bounds.size;
            shown.boxes.push(Drawn {
                fit: element.setup.fit,
                size: (
                    f32::from(size.width) * element.scale,
                    f32::from(size.height) * element.scale,
                ),
            });
        }
        shown
    }

    /// Tells the workers of `targets` how they are shown now.
    fn reshow(&self, targets: HashSet<Target>) {
        let Some(events) = &self.events else {
            return;
        };
        for target in targets {
            capture::show(&target, self.shown(&target), events);
        }
    }

    /// An element stopped controlling `target` on screen: unless another
    /// still does, what is queued for it and not yet run is dropped.
    fn release(&self, target: &Target) {
        let controlled = self.elements.values().any(|element| {
            element.visible && element.setup.control && element.setup.target == *target
        });
        if !controlled {
            control::cancel(target);
        }
    }

    /// Forgets the elements `gone` says go, then tells their machines.
    fn forget(&mut self, gone: impl Fn(&Element) -> bool) {
        let mut targets = HashSet::new();
        let mut controlled = HashSet::new();
        self.elements.retain(|_, element| {
            if !gone(element) {
                return true;
            }
            if element.setup.control {
                controlled.insert(element.setup.target.clone());
            }
            targets.insert(element.setup.target.clone());
            false
        });
        for target in &controlled {
            self.release(target);
        }
        self.reshow(targets);
    }
}

/// `frame` is what `target` shows now: the pictures it replaced go once
/// the GPU is done with them.
pub(crate) fn picture(
    target: &Target,
    frame: &Arc<RenderImage>,
    window: &mut Window,
    cx: &mut App,
) {
    let gone = STATE.with_borrow_mut(|state| {
        let pictures = state.pictures.entry(target.clone()).or_default();
        let same = pictures
            .current
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, frame));
        if !same && let Some(old) = pictures.current.replace(frame.clone()) {
            pictures.old.push_back(old);
        }
        let extra = pictures.old.len().saturating_sub(OLD_PICTURES);
        pictures.old.drain(..extra).collect::<Vec<_>>()
    });
    for picture in gone {
        cx.drop_image(picture, Some(window));
    }
}

/// Draws nothing; forgets the window's machines this frame and the one
/// before did not paint (a tab that closed, a pane that went). Goes last
/// in the window.
pub(crate) fn sweep() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, _| {
            let id = window.window_handle().window_id();
            STATE.with_borrow_mut(|state| {
                let sweep = state.sweeps.entry(id).or_default();
                let now = *sweep;
                *sweep += 1;
                state.forget(|element| element.setup.window == id && element.swept + 1 < now);
            });
        },
    )
    .absolute()
}

/// Lets go of the machines of a window that closed.
pub(crate) fn window_closed(id: WindowId) {
    STATE.with_borrow_mut(|state| {
        state.sweeps.remove(&id);
        state.forget(|element| element.setup.window == id);
    });
}

/// The controlled element `key`, its target and the guest pixel under
/// `position`, if it is over the guest's screen.
fn at(key: &str, position: Point<Pixels>) -> Option<(Target, Option<(u32, u32)>)> {
    locate(key, position, geometry::guest_pixel)
}

/// The same, with the pixel `pick` finds for where `position` falls.
fn locate(
    key: &str,
    position: Point<Pixels>,
    pick: fn(MachineFit, (u32, u32), (f32, f32), (f32, f32)) -> Option<(u32, u32)>,
) -> Option<(Target, Option<(u32, u32)>)> {
    STATE.with_borrow(|state| {
        let element = state.elements.get(key).filter(|e| e.setup.control)?;
        let origin = element.bounds.origin;
        let size = element.bounds.size;
        let pixel = pick(
            element.setup.fit,
            element.screen,
            (f32::from(size.width), f32::from(size.height)),
            (
                f32::from(position.x - origin.x),
                f32::from(position.y - origin.y),
            ),
        );
        Some((element.setup.target.clone(), pixel))
    })
}

/// A press on the element `key`: where a click or drag starts. Whether it
/// landed on the guest's screen.
pub(crate) fn press(key: &str, position: Point<Pixels>, right: bool) -> bool {
    let Some((_, Some(guest))) = at(key, position) else {
        return false;
    };
    STATE.with_borrow_mut(|state| {
        if let Some(element) = state.elements.get_mut(key) {
            element.pressed = Some(Pressed {
                right,
                at: position,
                guest,
            });
        }
    });
    true
}

/// The press on `key` released at `position`: a click where it went
/// down, or a drag to where it came up, the picture's nearest edge when
/// that is off it.
pub(crate) fn release(key: &str, position: Point<Pixels>, clicks: usize) {
    let pressed = STATE.with_borrow_mut(|state| state.elements.get_mut(key)?.pressed.take());
    let here = locate(key, position, geometry::nearest_pixel);
    let (Some(pressed), Some((target, here))) = (pressed, here) else {
        return;
    };
    let moved = f32::from(position.x - pressed.at.x).hypot(f32::from(position.y - pressed.at.y));
    let act = if moved < DRAG {
        let (x, y) = pressed.guest;
        // The first click of a double went already: this one only adds
        // to it.
        if clicks == 2 {
            control::send_second_click(&target, x, y, pressed.right);
            return;
        }
        Act::Click {
            x,
            y,
            right: pressed.right,
            double: false,
        }
    } else if let Some(to) = here {
        Act::Drag {
            from: pressed.guest,
            to,
            right: pressed.right,
        }
    } else {
        return;
    };
    control::send(&target, act);
}

/// The pointer moving over `key` with no button down.
pub(crate) fn hover(key: &str, position: Point<Pixels>) {
    let held =
        STATE.with_borrow(|state| state.elements.get(key).is_some_and(|e| e.pressed.is_some()));
    if held {
        return;
    }
    if let Some((target, Some((x, y)))) = at(key, position) {
        control::send(&target, Act::Move { x, y });
    }
}

/// The wheel turned `delta` pixels (positive: content down and right, as
/// GPUI gives it) over `key` at `position`.
/// Whether `position` was on the guest's picture, which takes the wheel;
/// the bars around it leave it to what holds the screen.
pub(crate) fn wheel(key: &str, position: Point<Pixels>, delta: Point<Pixels>) -> bool {
    let Some((target, Some((x, y)))) = at(key, position) else {
        return false;
    };
    let turned = STATE.with_borrow_mut(|state| {
        let element = state.elements.get_mut(key)?;
        // The guest scrolls down for a positive notch: the content up.
        let (dx, across) = geometry::notches(element.scrolled.0 - f32::from(delta.x));
        let (dy, down) = geometry::notches(element.scrolled.1 - f32::from(delta.y));
        element.scrolled = (across, down);
        Some((dx, dy))
    });
    if let Some((dx, dy)) = turned
        && (dx, dy) != (0, 0)
    {
        control::send(&target, Act::Scroll { x, y, dx, dy });
    }
    true
}

/// A key typed while a controlled machine in `window` has focus goes to
/// its guest, and nowhere else, if the screen is drawn in layer `above` or
/// higher and on screen: screens behind an open dialog or scrolled out of
/// sight hear nothing. Whether one took it.
pub(crate) fn keystroke(keystroke: &Keystroke, above: usize, window: &Window) -> bool {
    let Some(target) = focused(above, window) else {
        return false;
    };
    let modifiers = keystroke.modifiers;
    let held = Held {
        cmd: modifiers.platform,
        control: modifiers.control,
        alt: modifiers.alt,
        shift: modifiers.shift,
        function: modifiers.function,
    };
    match geometry::press(&keystroke.key, keystroke.key_char.as_deref(), held) {
        Some(Press::Text(text)) => control::send(&target, Act::Type(text)),
        Some(Press::Key(key)) => control::send(&target, Act::Key(key)),
        None => return false,
    }
    true
}

/// Whether a screen you control has the keyboard in `window`: the keys
/// typed there are the guest's, so a layer's printable shortcuts leave
/// them alone, as they do a text field's.
pub(crate) fn typing(window: &Window) -> bool {
    focused(0, window).is_some()
}

/// The machine a focused, visible screen you control in `window`, drawn
/// in layer `above` or higher, sends its keys to.
fn focused(above: usize, window: &Window) -> Option<Target> {
    let id = window.window_handle().window_id();
    STATE.with_borrow(|state| {
        state
            .elements
            .values()
            .find(|e| {
                e.setup.control
                    && e.visible
                    && e.setup.window == id
                    && e.setup.layer >= above
                    && e.focus.is_focused(window)
            })
            .map(|e| e.setup.target.clone())
    })
}
