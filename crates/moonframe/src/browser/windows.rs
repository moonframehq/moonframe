//! A page and the window it is in. A page belongs to its mod, not to a
//! window: drawn in another one than it was, as a mounted copy moved to a
//! window of its own is (`app:window` with an `id`), it goes there as it
//! is, without loading again.

use {
    super::{Browsers, Page},
    gpui_kit::*,
    std::rc::Rc,
};

impl Browsers {
    /// `window` is closing: takes its pages out of it, to be put in the
    /// window that draws them next. Called in the update that closes it, as
    /// GPUI takes a view out of its native window, which AppKit frees soon
    /// after.
    pub(crate) fn window_closing(&self, window: WindowId) {
        for page in self.pages.values() {
            let there = (page.window.get()).is_some_and(|of| of.window_id() == window);
            if !there {
                continue;
            }
            // Out while it leaves, as in `carry`.
            let view = page.native.take();
            if let Some(mut view) = view {
                view.leave();
                *page.native.borrow_mut() = Some(view);
            }
        }
    }

    /// Hides the pages in `window`, which goes on without the mod that drew
    /// them: no [`presenter`](super::presenter) of its hides them there. One
    /// drawn again shows again, and until then may give its place to a new
    /// one.
    pub(crate) fn leave_window(&mut self, window: WindowId) {
        for page in self.pages.values() {
            let there = (page.window.get()).is_some_and(|of| of.window_id() == window);
            if there && let Some(view) = &*page.native.borrow() {
                view.blur();
                view.hide();
            }
        }
        self.room.left(window);
        self.release_idle_profiles();
    }
}

impl Page {
    /// Whether its view is in `window`, or in none yet.
    pub(crate) fn is_in(&self, window: Option<WindowId>) -> bool {
        match (self.window.get(), window) {
            (Some(of), Some(window)) => of.window_id() == window,
            _ => true,
        }
    }

    pub(super) fn building(&self) -> bool {
        self.state.borrow().building
    }

    /// Whether its view is, or is being built, in another window.
    pub(super) fn elsewhere(&self, window: AnyWindowHandle) -> bool {
        !self.is_in(Some(window.window_id())) && (self.building() || self.native.borrow().is_some())
    }

    /// Brings its view to `window`, which draws it now, once this frame is
    /// done.
    pub(super) fn come_to(self: &Rc<Self>, window: &mut Window, cx: &mut App) {
        let handle = window.window_handle();
        if self.building() {
            // Once built (see `arrived`).
            self.wanted.set(Some(handle));
            return;
        }
        self.window.set(Some(handle));
        let page = self.clone();
        window.defer(cx, move |window, cx| {
            page.carry(window, cx);
            window.refresh();
        });
    }

    fn carry(&self, window: &mut Window, cx: &mut App) {
        // Out while it moves: AppKit may ask after the page meanwhile.
        let Some(mut view) = self.native.take() else {
            return;
        };
        match view.carry(window, cx) {
            Ok(()) => *self.native.borrow_mut() = Some(view),
            Err(error) => {
                // Built again there, where it was.
                tracing::warn!("browser {}: {error}", self.outbox.key);
                if let Some(document) = &self.document {
                    document.borrow_mut().lost();
                    self.dark.set(None);
                    return;
                }
                let address = view.url();
                let mut state = self.state.borrow_mut();
                state.pending = address.or_else(|| state.asked.clone());
            },
        }
    }

    /// Its view was built in `window`, or could not be: the windows that
    /// wait for it draw again.
    // Only the native web views build one; Linux has none yet.
    #[cfg_attr(
        not(all(feature = "browser", any(target_os = "macos", windows))),
        allow(dead_code)
    )]
    pub(super) fn arrived(&self, window: &mut Window, cx: &mut App) {
        window.refresh();
        if let Some(wanted) = self.wanted.take() {
            cx.defer(move |cx| {
                let _ = wanted.update(cx, |_, window, _| window.refresh());
            });
        }
    }
}
