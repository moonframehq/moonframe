//! Launcher mode on Windows and X11: what both do alike. The window itself is
//! the system's, in `launcher/windows.rs` and `launcher/x11.rs`.

use {
    crate::{hotkeys, launcher::system::Shown},
    futures::{StreamExt as _, channel::mpsc},
    gpui_kit::{App, Pixels, Size, Window},
    moonframe_core::Chord,
    std::{
        cell::{Cell, RefCell},
        time::{Duration, Instant},
    },
};

/// How long the mods have to put the launcher back to its resting look once
/// it hides, before the window leaves the screen for good.
const SETTLE: Duration = Duration::from_millis(80);
/// How long the keyboard is gone for before the launcher hides: X11 takes it
/// away for the length of a press, the one that shows the launcher included.
const LOST: Duration = Duration::from_millis(60);
/// How long the window manager has to hand it the keyboard.
const GIVEN: Duration = Duration::from_millis(250);

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static WINDOW: RefCell<Option<Shown>> = const { RefCell::new(None) };
    /// The size asked for, which a hidden window does not have on Windows.
    static SIZE: Cell<Size<Pixels>> = const {
        Cell::new(Size {
            width: Pixels::ZERO,
            height: Pixels::ZERO,
        })
    };
    /// Since when it shows, while it does.
    static UP: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Hears of each hide.
    static HIDDEN: RefCell<Option<mpsc::UnboundedSender<()>>> = const { RefCell::new(None) };
}

pub(crate) fn on() -> bool {
    ON.get()
}

pub(crate) fn is(window: &Window) -> bool {
    on() && WINDOW.with_borrow(|held| held.as_ref().is_some_and(|held| held.is(window)))
}

/// Makes the app a launcher shown by `keys`. Before its window opens.
pub(crate) fn start(keys: &str, cx: &mut App) {
    if !Shown::possible() {
        tracing::warn!("launcher: no X11 display, so the window is a normal one");
        return;
    }
    ON.set(true);
    hotkeys::serve(cx);
    let held = Chord::parse(keys).and_then(|chord| hotkeys::hold(keys, &chord, toggle, stands));
    if let Err(problem) = held {
        tracing::warn!("launcher: cannot hold {keys}: {problem}");
    }
}

/// Says so when the system did not give it the shortcut.
fn stands(keys: &str, state: hotkeys::State) {
    if state != hotkeys::State::Claimed {
        tracing::warn!(
            "launcher: {keys} cannot be held here, or another app has it; \
             starting the app again shows the launcher"
        );
    }
}

/// The window will be `size`.
pub(super) fn sized(size: Size<Pixels>) {
    SIZE.set(size);
}

pub(crate) fn attach(window: &mut Window, cx: &mut App) {
    match Shown::new(window, SIZE.get()) {
        Ok(shown) => WINDOW.with_borrow_mut(|held| *held = Some(shown)),
        Err(problem) => {
            tracing::warn!("launcher: {problem}");
            return;
        },
    }
    let (sender, mut hidden) = mpsc::unbounded();
    HIDDEN.with_borrow_mut(|slot| *slot = Some(sender));
    cx.spawn(async move |cx| {
        while hidden.next().await.is_some() {
            cx.background_executor().timer(SETTLE).await;
            // Pressed again meanwhile: it stays.
            if UP.get().is_none() {
                WINDOW.with_borrow(|held| {
                    if let Some(held) = held {
                        held.settle();
                    }
                });
            }
        }
    })
    .detach();
}

/// The main window lost the keyboard: it hides, if that lasts.
pub(super) fn focus_lost(cx: &App) {
    let Some(shown) = UP.get() else {
        return;
    };
    cx.spawn(async move |cx| {
        let wait = LOST.max(GIVEN.saturating_sub(shown.elapsed()));
        cx.background_executor().timer(wait).await;
        let Some(focused) = WINDOW.with_borrow(|held| held.as_ref().map(Shown::focused)) else {
            return;
        };
        let focused = focused.await;
        // Hidden meanwhile, or shown anew: nothing to do with this.
        if UP.get() == Some(shown) && !focused {
            hide();
        }
    })
    .detach();
}

/// The shortcut: shows the launcher, or hides it.
pub(crate) fn toggle() {
    if UP.get().is_some() {
        hide();
    } else {
        show();
    }
}

pub(crate) fn show() {
    if with(Shown::show) {
        UP.set(Some(Instant::now()));
    }
}

pub(crate) fn hide() {
    if UP.take().is_none() {
        return;
    }
    with(Shown::hide);
    HIDDEN.with_borrow(|hidden| {
        if let Some(hidden) = hidden {
            let _ = hidden.unbounded_send(());
        }
    });
}

/// Runs `act` on the window: whether it was there and did it.
fn with(act: impl FnOnce(&Shown) -> Result<(), String>) -> bool {
    WINDOW.with_borrow(|held| {
        let Some(held) = held else {
            return false;
        };
        act(held)
            .inspect_err(|problem| tracing::warn!("launcher: {problem}"))
            .is_ok()
    })
}
