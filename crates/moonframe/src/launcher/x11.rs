//! The launcher's window on X11, over a connection of its own: GPUI's shows
//! no window it was told to keep hidden, nor hides one.
//!
//! It is a window the window manager knows, asked to be bare, above the
//! others and out of the taskbar, rather than one that goes round the window
//! manager: that one never has the keyboard under XWayland. The window
//! manager gives the keyboard back once it hides.
//!
//! Showing it asks the X server where the pointer and the screens are, so a
//! thread does it all, in the order asked: the app's own never waits for the
//! server.

use {
    futures::channel::oneshot,
    gpui_kit::{Pixels, Size, Window},
    raw_window_handle::RawWindowHandle,
    std::{
        sync::mpsc::{Receiver, Sender, channel},
        thread,
    },
    x11rb::{
        connection::Connection as _,
        properties::{WmSizeHints, WmSizeHintsSpecification},
        protocol::{
            randr::ConnectionExt as _,
            xproto::{
                AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask,
                InputFocus, PropMode, StackMode, UNMAP_NOTIFY_EVENT, UnmapNotifyEvent,
            },
        },
        rust_connection::RustConnection,
        wrapper::ConnectionExt as _,
    },
};

/// How far down the screen the window's top is, as a share of its height.
const DOWN: f64 = 0.16;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        // keep-sorted start
        _MOTIF_WM_HINTS,
        _NET_ACTIVE_WINDOW,
        _NET_SUPPORTING_WM_CHECK,
        _NET_WM_STATE,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_SKIP_PAGER,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_UTILITY,
        // keep-sorted end
    }
}

enum Ask {
    Show,
    Hide,
    Focused(oneshot::Sender<bool>),
}

/// The window, by the thread that shows and hides it.
pub(super) struct Shown {
    window: u32,
    asks: Sender<Ask>,
}

/// The same, on that thread.
struct Mapped {
    x11: RustConnection,
    root: u32,
    window: u32,
    atoms: Atoms,
}

/// The X11 window of a GPUI window.
fn id(window: &Window) -> Option<u32> {
    match raw_window_handle::HasWindowHandle::window_handle(window)
        .ok()?
        .as_raw()
    {
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
        _ => None,
    }
}

impl Shown {
    pub(super) fn possible() -> bool {
        std::env::var_os("DISPLAY").is_some_and(|display| !display.is_empty())
    }

    pub(super) fn new(window: &Window, _: Size<Pixels>) -> Result<Self, String> {
        let window = id(window).ok_or("the main window has no X11 window")?;
        let (asks, asked) = channel();
        thread::Builder::new()
            .name("launcher".to_owned())
            .spawn(move || match Mapped::open(window) {
                Ok(mapped) => mapped.work(&asked),
                Err(error) => tracing::warn!("launcher: cannot reach the X server: {error}"),
            })
            .map_err(|error| error.to_string())?;
        // GPUI puts every X11 window on screen as it opens, asked to or not.
        let shown = Self { window, asks };
        shown.hide()?;
        Ok(shown)
    }

    /// Whether it has the keyboard: the X server's word, as GPUI also hears
    /// of the moment a shortcut takes it away.
    pub(super) fn focused(&self) -> impl Future<Output = bool> + use<> {
        let (answer, answered) = oneshot::channel();
        let asked = self.ask(Ask::Focused(answer));
        async move { asked.is_ok() && answered.await.unwrap_or(false) }
    }

    fn ask(&self, ask: Ask) -> Result<(), String> {
        self.asks
            .send(ask)
            .map_err(|_| "the X server is gone".to_owned())
    }

    pub(super) fn show(&self) -> Result<(), String> {
        self.ask(Ask::Show)
    }

    pub(super) fn hide(&self) -> Result<(), String> {
        self.ask(Ask::Hide)
    }

    /// An unmapped window keeps no picture, so no old one can flash.
    pub(super) fn settle(&self) {}

    pub(super) fn is(&self, window: &Window) -> bool {
        id(window) == Some(self.window)
    }
}

impl Mapped {
    fn open(window: u32) -> Result<Self, Box<dyn std::error::Error>> {
        let (x11, screen) = x11rb::connect(None)?;
        let root = x11.setup().roots.get(screen).ok_or("no screen")?.root;
        let atoms = Atoms::new(&x11)?.reply()?;
        Ok(Self {
            x11,
            root,
            window,
            atoms,
        })
    }

    /// Does what is asked, until the app quits.
    fn work(&self, asked: &Receiver<Ask>) {
        for ask in asked {
            let (what, done) = match ask {
                Ask::Show => ("show", self.map()),
                Ask::Hide => ("hide", self.unmap()),
                Ask::Focused(answer) => {
                    let _ = answer.send(self.focused());
                    continue;
                },
            };
            if let Err(error) = done {
                tracing::warn!("launcher: cannot {what} the window: {error}");
            }
        }
    }

    fn focused(&self) -> bool {
        let focus = self.x11.get_input_focus().ok();
        focus
            .and_then(|asked| asked.reply().ok())
            .is_some_and(|focus| focus.focus == self.window)
    }

    fn map(&self) -> Result<(), Box<dyn std::error::Error>> {
        let (x, y) = self.place()?;
        self.describe(x, y)?;
        self.x11.configure_window(
            self.window,
            &ConfigureWindowAux::new()
                .x(x)
                .y(y)
                .stack_mode(StackMode::ABOVE),
        )?;
        self.x11.map_window(self.window)?;
        // Source 2, the user's own doing: a window manager holds back an
        // app that takes the keyboard by itself.
        let ask = ClientMessageEvent::new(32, self.window, self.atoms._NET_ACTIVE_WINDOW, [
            2,
            x11rb::CURRENT_TIME,
            0,
            0,
            0,
        ]);
        self.tell_manager(ask)?;
        if !self.managed()? {
            self.x11
                .set_input_focus(InputFocus::PARENT, self.window, x11rb::CURRENT_TIME)?;
        }
        self.x11.flush()?;
        Ok(())
    }

    /// What the window manager reads as it maps the window. It forgets the
    /// state each time the window goes, so this is said each time.
    fn describe(&self, x: i32, y: i32) -> Result<(), Box<dyn std::error::Error>> {
        let atoms = &self.atoms;
        let set = |property, kind: u32, values: &[u32]| {
            self.x11
                .change_property32(PropMode::REPLACE, self.window, property, kind, values)
        };
        set(atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM.into(), &[
            atoms._NET_WM_WINDOW_TYPE_UTILITY
        ])?;
        set(atoms._NET_WM_STATE, AtomEnum::ATOM.into(), &[
            atoms._NET_WM_STATE_ABOVE,
            atoms._NET_WM_STATE_SKIP_TASKBAR,
            atoms._NET_WM_STATE_SKIP_PAGER,
        ])?;
        // Only the second field says anything: decorations, none.
        set(atoms._MOTIF_WM_HINTS, atoms._MOTIF_WM_HINTS, &[
            2, 0, 0, 0, 0,
        ])?;
        let mut hints = WmSizeHints::get_normal_hints(&self.x11, self.window)?
            .reply()?
            .unwrap_or_default();
        hints.position = Some((WmSizeHintsSpecification::UserSpecified, x, y));
        hints.set_normal_hints(&self.x11, self.window)?;
        Ok(())
    }

    fn unmap(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.x11.unmap_window(self.window)?;
        // Also told so, for a window manager that missed the first.
        self.tell_manager(UnmapNotifyEvent {
            response_type: UNMAP_NOTIFY_EVENT,
            sequence: 0,
            event: self.root,
            window: self.window,
            from_configure: false,
        })?;
        self.x11.flush()?;
        Ok(())
    }

    fn tell_manager(
        &self,
        event: impl Into<[u8; 32]>,
    ) -> Result<(), x11rb::errors::ConnectionError> {
        let heard = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.x11.send_event(false, self.root, heard, event)?;
        Ok(())
    }

    fn managed(&self) -> Result<bool, Box<dyn std::error::Error>> {
        let check = self.atoms._NET_SUPPORTING_WM_CHECK;
        let found = self
            .x11
            .get_property(false, self.root, check, AtomEnum::WINDOW, 0, 1)?
            .reply()?;
        Ok(found.value_len > 0)
    }

    /// Where it goes: centred near the top of the monitor the pointer is on.
    fn place(&self) -> Result<(i32, i32), Box<dyn std::error::Error>> {
        let pointer = self.x11.query_pointer(self.root)?;
        let size = self.x11.get_geometry(self.window)?;
        let monitors = self.x11.randr_get_monitors(self.root, true)?;
        let whole = self.x11.get_geometry(self.root)?;
        let (pointer, size, whole) = (pointer.reply()?, size.reply()?, whole.reply()?);
        let (px, py) = (i32::from(pointer.root_x), i32::from(pointer.root_y));
        let mut areas = monitors.reply().map_or_else(
            |_| Vec::new(),
            |found| {
                found
                    .monitors
                    .iter()
                    .map(|monitor| {
                        (
                            i32::from(monitor.x),
                            i32::from(monitor.y),
                            i32::from(monitor.width),
                            i32::from(monitor.height),
                        )
                    })
                    .collect()
            },
        );
        areas.push((0, 0, i32::from(whole.width), i32::from(whole.height)));
        let (x, y, width, height) = areas
            .iter()
            .find(|(x, y, width, height)| {
                (*x..x + width).contains(&px) && (*y..y + height).contains(&py)
            })
            .copied()
            .unwrap_or(areas[0]);
        Ok((
            x + (width - i32::from(size.width)) / 2,
            y + (f64::from(height) * DOWN) as i32,
        ))
    }
}
