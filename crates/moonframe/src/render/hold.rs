//! A long press (`hold`): its message goes out while the button is still
//! down, and the release that ends it is no click, of whatever is under it.

use {
    super::pointer::Sender,
    gpui_kit::{
        Bounds, Div, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
        MouseUpEvent, ParentElement as _, Pixels, Stateful, Styled as _, WeakEntity, canvas,
    },
    moonframe_core::Data,
    std::{
        cell::{Cell, RefCell},
        rc::Rc,
        time::Duration,
    },
};

/// How long a press stays before it is a long one.
pub(crate) const HOLD: Duration = Duration::from_millis(400);

thread_local! {
    /// Waits for the press under way to become a long one. Kept here, as the
    /// element is a new one each frame; dropped, it no longer waits.
    static WAIT: RefCell<Option<gpui_kit::Task<()>>> = const { RefCell::new(None) };
    /// The press under way was a long one: its release is not a click.
    static HELD: Cell<bool> = const { Cell::new(false) };
}

/// Follows every press of a window, for its root to draw: one also ends when
/// the element it began on is no longer there to hear of it.
pub(crate) fn watch() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, (), window, _| {
            // Ahead of every element, so before any of them waits.
            window.on_mouse_event(|_: &MouseDownEvent, phase, _, _| {
                if phase.capture() {
                    WAIT.set(None);
                    HELD.set(false);
                }
            });
            window.on_mouse_event(|_: &MouseUpEvent, phase, _, cx| {
                if phase.capture() {
                    WAIT.set(None);
                    // Forgotten only once the click it would be was handled.
                    cx.defer(|_| HELD.set(false));
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// Whether the release being handled ends a long press, so is no click.
pub(in crate::render) fn ends() -> bool {
    HELD.get()
}

/// The `hold` of an element, kept as long as it is drawn with one, frame after
/// frame. One removed or disabled meanwhile has none, or what took its place
/// has another.
struct Shown(Data);

/// `element`, sending `msg` once a press has stayed on it.
pub(super) fn attach(
    element: Stateful<Div>,
    msg: Data,
    bounds: &Rc<Cell<Bounds<Pixels>>>,
    sender: &Sender,
) -> Stateful<Div> {
    let (bounds, sender) = (bounds.clone(), sender.clone());
    let shown = Rc::new(RefCell::new(WeakEntity::<Shown>::new_invalid()));
    let mark = {
        let (shown, now) = (shown.clone(), msg.clone());
        canvas(
            move |_, window, cx| {
                let state = window.use_keyed_state("hold", cx, |_, _| Shown(now.clone()));
                state.update(cx, |state, _| {
                    if state.0 != now {
                        state.0 = now;
                    }
                });
                shown.replace(state.downgrade());
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_0()
    };
    element
        .child(mark)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            // The innermost hears a press first, and it is that one's.
            if WAIT.with_borrow(Option::is_some) {
                return;
            }
            let (msg, bounds, sender) = (msg.clone(), bounds.clone(), sender.clone());
            let shown = shown.borrow().clone();
            let wait = window.spawn(cx, async move |cx| {
                cx.background_executor().timer(HOLD).await;
                let _ = cx.update(|window, cx| {
                    // Gone meanwhile, or dragged off, the press asks for nothing.
                    let same = shown.upgrade().is_some_and(|shown| shown.read(cx).0 == msg);
                    if !same || !bounds.get().contains(&window.mouse_position()) {
                        return;
                    }
                    HELD.set(true);
                    sender.send(msg, window, cx);
                });
            });
            WAIT.set(Some(wait));
        })
}
