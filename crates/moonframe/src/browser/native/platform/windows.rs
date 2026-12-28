//! A page as a WebView2 child window.

use {
    super::Native,
    gpui_kit::Window,
    std::{cell::Cell, path::PathBuf},
    wry::raw_window_handle::{
        HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
    },
};

/// Refuses unconfirmed downloads on Windows until a host Save dialog
/// is wired, rather than silently dropping page-controlled files into
/// Downloads.
pub(super) fn confirm_download(_destination: &mut PathBuf) -> bool {
    false
}

impl Native {
    pub(super) fn new(view: wry::WebView) -> Self {
        Self {
            view,
            shown: Cell::new(false),
            placed: Cell::new(None),
            zoom: Cell::new(1.0),
        }
    }
}

pub(super) fn parent(window: &Window) -> Result<Parent, String> {
    // Window has an inherent `window_handle` of its own.
    match HasWindowHandle::window_handle(window)
        .map_err(|error| error.to_string())?
        .as_raw()
    {
        RawWindowHandle::Win32(handle) => Ok(Parent(handle)),
        _ => Err("not a Win32 window".to_owned()),
    }
}

/// The window's HWND, as the handle wry builds a child of: a GPUI
/// window's own handle borrows the window, which an awaiting future
/// cannot hold.
pub(super) struct Parent(Win32WindowHandle);

impl Parent {
    pub(super) fn hwnd(&self) -> isize {
        self.0.hwnd.get()
    }
}

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // SAFETY: the HWND was read from the open window in the poll
        // in which wry makes its child of it, before the build first
        // waits. Windows checks an HWND on every use, so a window
        // that closes meanwhile fails the build's later calls.
        Ok(unsafe { WindowHandle::borrow_raw(self.0.into()) })
    }
}
