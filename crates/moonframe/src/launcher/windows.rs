//! The launcher's window on Windows.
//!
//! A hidden window keeps the last picture it drew, which would flash at the
//! next press. So it hides by leaving the screen, draws the resting look
//! there, and only then is hidden ([`Shown::settle`]).

#![allow(unsafe_code, reason = "Win32 windows; see the SAFETY notes")]

use {
    gpui_kit::{Pixels, Size, Window},
    raw_window_handle::RawWindowHandle,
    std::cell::Cell,
    windows::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
        },
        UI::{
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::{
                GetForegroundWindow, GetWindowRect, HWND_TOPMOST, IsWindow, SET_WINDOW_POS_FLAGS,
                SW_HIDE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
                SetForegroundWindow, SetWindowPos, ShowWindow,
            },
        },
    },
};

/// How far down the screen the window's top is, as a share of its height.
const DOWN: f64 = 0.16;
/// Where Windows itself puts a window that shows nowhere.
const AWAY: i32 = -32_000;

pub(super) struct Shown {
    window: HWND,
    /// What had the keyboard before.
    before: Cell<HWND>,
}

/// The Win32 window of a GPUI window.
fn handle(window: &Window) -> Option<HWND> {
    match raw_window_handle::HasWindowHandle::window_handle(window)
        .ok()?
        .as_raw()
    {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

// SAFETY, for every call below: `window` is the app's main window, which lives
// as long as the app, called from the thread that made it. Other windows'
// handles are only compared and passed back, and a stale one makes a call fail.
impl Shown {
    pub(super) fn possible() -> bool {
        true
    }

    pub(super) fn new(gpui: &Window, size: Size<Pixels>) -> Result<Self, String> {
        let window = handle(gpui).ok_or("the main window has no Win32 window")?;
        let shown = Self {
            window,
            before: Cell::new(HWND::default()),
        };
        // GPUI sizes a window kept hidden only when it shows it itself.
        // SAFETY: see above.
        let scale = f64::from(unsafe { GetDpiForWindow(window) }) / 96.0;
        let pixels = |length: f64| (length * scale).round() as i32;
        let (width, height) = (
            pixels(f64::from(f32::from(size.width))),
            pixels(f64::from(f32::from(size.height))),
        );
        // SAFETY: see above.
        unsafe {
            SetWindowPos(
                window,
                None,
                AWAY,
                AWAY,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        }
        .map_err(|error| format!("cannot size the window: {error}"))?;
        Ok(shown)
    }

    pub(super) fn is(&self, window: &Window) -> bool {
        handle(window) == Some(self.window)
    }

    pub(super) fn focused(&self) -> impl Future<Output = bool> + use<> {
        // SAFETY: see above.
        std::future::ready(unsafe { GetForegroundWindow() == self.window })
    }

    pub(super) fn show(&self) -> Result<(), String> {
        // SAFETY: see above.
        let front = unsafe { GetForegroundWindow() };
        if front != self.window {
            self.before.set(front);
        }
        let (x, y) = self.place(front)?;
        self.position(Some(HWND_TOPMOST), x, y, SWP_NOSIZE | SWP_SHOWWINDOW)?;
        // SAFETY: see above. The shortcut was this app's, which lets it take
        // the keyboard.
        if !unsafe { SetForegroundWindow(self.window) }.as_bool() {
            tracing::warn!("launcher: Windows kept the keyboard where it was");
        }
        Ok(())
    }

    pub(super) fn hide(&self) -> Result<(), String> {
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        self.position(None, AWAY, AWAY, flags)?;
        let before = self.before.take();
        // A click elsewhere gave the keyboard away already.
        // SAFETY: see above.
        unsafe {
            if GetForegroundWindow() == self.window && IsWindow(Some(before)).as_bool() {
                let _ = SetForegroundWindow(before);
            }
        }
        Ok(())
    }

    /// Hides it for good, once it has drawn its resting look.
    pub(super) fn settle(&self) {
        // SAFETY: see above.
        let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
    }

    fn position(
        &self,
        after: Option<HWND>,
        x: i32,
        y: i32,
        flags: SET_WINDOW_POS_FLAGS,
    ) -> Result<(), String> {
        // SAFETY: see above.
        unsafe { SetWindowPos(self.window, after, x, y, 0, 0, flags) }
            .map_err(|error| format!("cannot move the window: {error}"))
    }

    /// Centred near the top of the screen `front`, the app in use, is on.
    fn place(&self, front: HWND) -> Result<(i32, i32), String> {
        let mut size = RECT::default();
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        // SAFETY: see above; both structures are this function's own.
        unsafe {
            GetWindowRect(self.window, &raw mut size)
                .map_err(|error| format!("cannot size the window: {error}"))?;
            let on = MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY);
            if !GetMonitorInfoW(on, &raw mut monitor).as_bool() {
                return Err("no screen to show the window on".to_owned());
            }
        }
        let area = monitor.rcWork;
        let height = f64::from(area.bottom - area.top);
        Ok((
            area.left + (area.right - area.left - (size.right - size.left)) / 2,
            area.top + (height * DOWN) as i32,
        ))
    }
}
