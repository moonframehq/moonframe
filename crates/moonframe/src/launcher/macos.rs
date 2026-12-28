//! Launcher mode with AppKit; see the parent module for what it does.

#![allow(unsafe_code, reason = "AppKit through objc2; see the SAFETY notes")]

use {
    crate::{hotkeys, launcher::timing},
    block2::RcBlock,
    futures::{StreamExt as _, channel::mpsc},
    gpui_kit::{ActivationPolicy, App, Window},
    moonframe_core::Chord,
    objc2::{
        ClassType, MainThreadMarker, msg_send,
        rc::Retained,
        runtime::{AnyObject, NSObjectProtocol, ProtocolObject},
    },
    objc2_app_kit::{
        NSApplication, NSSavePanel, NSScreen, NSView, NSWindow, NSWindowAnimationBehavior,
        NSWindowDidResignKeyNotification,
    },
    objc2_foundation::{NSNotification, NSNotificationCenter, NSPoint},
    raw_window_handle::RawWindowHandle,
    std::{
        cell::{Cell, RefCell},
        ptr::{self, NonNull},
        time::{Duration, Instant},
    },
};

/// How far down the screen the window's top is, as a share of its height.
const DOWN: f64 = 0.16;
/// How long the mods have to put the launcher back to its resting look once
/// it hides, before that is drawn, ready for the next press.
const SETTLE: Duration = Duration::from_millis(60);

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    /// The main window, once [`attach`] has it.
    static WINDOW: RefCell<Option<Retained<NSWindow>>> = const { RefCell::new(None) };
    /// A hide is under way: AppKit tells the window it resigned key inside it.
    static HIDING: Cell<bool> = const { Cell::new(false) };
    /// Hears of each hide.
    static HIDDEN: RefCell<Option<mpsc::UnboundedSender<()>>> = const { RefCell::new(None) };
}

pub(crate) fn on() -> bool {
    ON.get()
}

pub(crate) fn is(window: &Window) -> bool {
    on() && native(window)
        .zip(held())
        .is_some_and(|(a, b)| ptr::eq(&*a, &*b))
}

/// Makes the app a launcher shown by `keys`. Before its window opens.
pub(crate) fn start(keys: &str, cx: &mut App) {
    ON.set(true);
    cx.set_activation_policy(ActivationPolicy::Accessory);
    let held = Chord::parse(keys).and_then(|chord| hotkeys::hold(keys, &chord, toggle, stands));
    if let Err(problem) = held {
        tracing::warn!("launcher: cannot hold {keys}: {problem}");
    }
}

/// Says so when the system did not give it the shortcut.
fn stands(keys: &str, state: hotkeys::State) {
    if state != hotkeys::State::Claimed {
        tracing::warn!("launcher: another app holds {keys}");
    }
}

pub(crate) fn attach(window: &Window, cx: &mut App) {
    let Some(panel) = native(window) else {
        tracing::warn!("launcher: the main window has no AppKit window");
        return;
    };
    // AppKit fades a panel in, which reads as lag.
    panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
    // The shell draws its shadow; AppKit's would keep an earlier shape.
    panel.setHasShadow(false);
    panel.setHidesOnDeactivate(false);
    let lost = RcBlock::new(|_: NonNull<NSNotification>| {
        if !dialog_up() {
            hide();
        }
    });
    // SAFETY: AppKit's own notification name; main thread; the block keeps no
    // borrow across the call.
    let watch: Retained<ProtocolObject<dyn NSObjectProtocol>> = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSWindowDidResignKeyNotification),
            Some(&panel),
            None,
            &lost,
        )
    };
    // The window lives as long as the app.
    std::mem::forget(watch);
    WINDOW.with_borrow_mut(|slot| *slot = Some(panel));

    let (sender, mut hidden) = mpsc::unbounded();
    HIDDEN.with_borrow_mut(|slot| *slot = Some(sender));
    cx.spawn(async move |cx| {
        // The first frame, its fonts and shaders, before the first press.
        cx.background_executor().timer(SETTLE).await;
        warm();
        while hidden.next().await.is_some() {
            cx.background_executor().timer(SETTLE).await;
            // Pressed again meanwhile: it draws by itself.
            if held().is_some_and(|window| !window.isVisible()) {
                draw();
            }
        }
    })
    .detach();
    timing::bench(cx);
}

/// Has the window drawn and composited once, unseen: ordered in fully
/// transparent, then out.
fn warm() {
    let Some(window) = held().filter(|window| !window.isVisible()) else {
        return;
    };
    window.setAlphaValue(0.0);
    window.orderFrontRegardless();
    draw();
    window.orderOut(None);
    window.setAlphaValue(1.0);
}

/// The shortcut: shows the launcher, or hides it.
pub(crate) fn toggle() {
    if held().is_some_and(|window| window.isVisible()) {
        hide();
    } else {
        show();
    }
}

pub(crate) fn show() {
    let (Some(window), Some(main)) = (held(), MainThreadMarker::new()) else {
        return;
    };
    let pressed = Instant::now();
    place(&window, main);
    // What changed while hidden goes on screen with the window.
    draw();
    let drawn = Instant::now();
    window.makeKeyAndOrderFront(None);
    timing::shown(&window, main, pressed, drawn);
}

pub(crate) fn hide() {
    let Some(window) = held() else {
        return;
    };
    if HIDING.get() || !window.isVisible() {
        return;
    }
    HIDING.set(true);
    window.orderOut(None);
    HIDING.set(false);
    HIDDEN.with_borrow(|hidden| {
        if let Some(hidden) = hidden {
            let _ = hidden.unbounded_send(());
        }
    });
}

/// Draws now what GPUI has yet to draw, which is nothing when nothing
/// changed. A hidden window gets no frames of its own.
fn draw() {
    let Some(view) = held()
        .and_then(|window| window.contentView())
        .and_then(gpui_view)
    else {
        return;
    };
    // SAFETY: `layer` is a CALayer or nil, and both calls on it take nothing
    // and return nothing; main thread. GPUI's view is the layer's delegate
    // and draws in the second.
    unsafe {
        let layer: Option<Retained<AnyObject>> = msg_send![&view, layer];
        if let Some(layer) = layer {
            let () = msg_send![&layer, setNeedsDisplay];
            let () = msg_send![&layer, displayIfNeeded];
        }
    }
}

/// The view GPUI draws in: `view`, or one inside it.
fn gpui_view(view: Retained<NSView>) -> Option<Retained<NSView>> {
    if view.class().name().to_bytes().starts_with(b"GPUI") {
        return Some(view);
    }
    view.subviews().iter().find_map(gpui_view)
}

/// Centres the window near the top of the screen the user types in.
fn place(window: &NSWindow, main: MainThreadMarker) {
    let Some(screen) = NSScreen::mainScreen(main) else {
        return;
    };
    let area = screen.visibleFrame();
    let size = window.frame().size;
    let at = NSPoint::new(
        (area.origin.x + (area.size.width - size.width) / 2.0).round(),
        (area.origin.y + area.size.height * (1.0 - DOWN) - size.height).round(),
    );
    if window.frame().origin != at {
        window.setFrameOrigin(at);
    }
}

/// Whether a sheet is on the window, or an open or save panel of the app is
/// up: those take the keyboard without the user leaving.
fn dialog_up() -> bool {
    let (Some(window), Some(main)) = (held(), MainThreadMarker::new()) else {
        return false;
    };
    window.attachedSheet().is_some()
        || NSApplication::sharedApplication(main)
            .windows()
            .iter()
            .any(|window| window.isVisible() && window.isKindOfClass(NSSavePanel::class()))
}

/// The window, a clone: AppKit calls back into this module from its own
/// calls, so no borrow of the slot lives across one.
fn held() -> Option<Retained<NSWindow>> {
    WINDOW.with_borrow(Clone::clone)
}

/// The AppKit window of a GPUI window.
fn native(window: &Window) -> Option<Retained<NSWindow>> {
    // Window has an inherent `window_handle` of its own.
    let handle = raw_window_handle::HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: the handle holds the window's live view, read on the main
    // thread, where this runs.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    view.window()
}
