//! A long press (`hold`): its message goes out while the button is still
//! down, and the release that ends it is no click.

use {
    super::pointer::Sender,
    gpui_kit::{
        App, Bounds, ClickEvent, Div, InteractiveElement as _, MouseButton, Pixels, Stateful,
        Window,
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

/// `element`, sending `msg` once a press has stayed on it.
pub(super) fn attach(
    element: Stateful<Div>,
    msg: Data,
    bounds: &Rc<Cell<Bounds<Pixels>>>,
    sender: &Sender,
) -> Stateful<Div> {
    let (bounds, sender) = (bounds.clone(), sender.clone());
    element
        // Every one under the pointer starts over, before any of them waits.
        .capture_any_mouse_down(|_, _, _| {
            WAIT.set(None);
            HELD.set(false);
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            // The innermost hears a press first, and it is that one's.
            if WAIT.with_borrow(Option::is_some) {
                return;
            }
            let (msg, bounds, sender) = (msg.clone(), bounds.clone(), sender.clone());
            let wait = window.spawn(cx, async move |cx| {
                cx.background_executor().timer(HOLD).await;
                let _ = cx.update(|window, cx| {
                    // Dragged off it, the press asks for nothing.
                    if !bounds.get().contains(&window.mouse_position()) {
                        return;
                    }
                    HELD.set(true);
                    sender.send(msg, window, cx);
                });
            });
            WAIT.set(Some(wait));
        })
        // Ahead of the click, which keeps the release from everyone else.
        .capture_any_mouse_up(|_, _, cx| released(cx))
        .on_mouse_up_out(MouseButton::Left, |_, _, cx| released(cx))
}

/// Each one drawn hears of every release, also of a press on another: that it
/// was a long one is forgotten only once its click was handled.
fn released(cx: &mut App) {
    WAIT.set(None);
    cx.defer(|_| HELD.set(false));
}

/// `click`, but on an element that `holds`, not for the release of a long press.
pub(super) fn unless_held(
    holds: bool,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |event, window, cx| {
        if holds && HELD.take() {
            cx.stop_propagation();
            return;
        }
        click(event, window, cx);
    }
}
