//! The clipboard, over X11: the X server says when it changes, so nothing is
//! asked of other apps until then. On a Wayland desktop XWayland passes on
//! what native apps copy.

use {
    std::{
        cell::RefCell,
        thread,
        time::{Duration, Instant},
    },
    x11rb::{
        connection::Connection as _,
        protocol::{
            Event,
            xfixes::{ConnectionExt as _, SelectionEventMask},
            xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, WindowClass},
        },
        rust_connection::RustConnection,
    },
};

type Failure = Box<dyn std::error::Error>;

/// How long the app that copied may take to hand it over.
const PATIENCE: Duration = Duration::from_millis(300);
/// Text kept at most, in the X server's units of four bytes.
const LONGEST: u32 = 256 * 1024 / 4;
/// What password managers mark a password with.
const PRIVATE: &str = "x-kde-passwordManagerHint";

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        // keep-sorted start
        _NET_ACTIVE_WINDOW,
        CLIPBOARD,
        MOONCAST,
        TARGETS,
        UTF8_STRING,
        // keep-sorted end
    }
}

pub(crate) fn copy(text: &str) {
    thread_local! {
        /// Kept, or what was copied goes with it.
        static CLIPBOARD: RefCell<Option<arboard::Clipboard>> = const { RefCell::new(None) };
    }
    let done = CLIPBOARD.with_borrow_mut(|held| {
        let clipboard = match held {
            Some(clipboard) => clipboard,
            None => held.insert(arboard::Clipboard::new()?),
        };
        clipboard.set_text(text)
    });
    if let Err(error) = done {
        tracing::warn!("cannot copy: {error}");
    }
}

#[derive(Default)]
pub(crate) struct Board {
    /// The outer `None` until the first look.
    listener: Option<Option<Listener>>,
}

impl Board {
    pub(crate) fn read(&mut self) -> Option<(String, Option<String>)> {
        let listener = self.listener.get_or_insert_with(|| {
            Listener::new()
                .inspect_err(|error| tracing::warn!("cannot follow the clipboard: {error}"))
                .ok()
        });
        listener.as_ref()?.read().unwrap_or_else(|error| {
            tracing::warn!("cannot read the clipboard: {error}");
            // A lost X server does not come back.
            *listener = None;
            None
        })
    }
}

struct Listener {
    x11: RustConnection,
    root: u32,
    window: u32,
    atoms: Atoms,
}

impl Listener {
    fn new() -> Result<Self, Failure> {
        let (x11, screen) = x11rb::connect(None)?;
        let root = x11.setup().roots.get(screen).ok_or("no screen")?.root;
        let atoms = Atoms::new(&x11)?.reply()?;
        // Never shown: what a selection is handed to has to be a window.
        let window = x11.generate_id()?;
        x11.create_window(
            0,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new(),
        )?
        .check()?;
        x11.xfixes_query_version(5, 0)?.reply()?;
        x11.xfixes_select_selection_input(
            window,
            atoms.CLIPBOARD,
            SelectionEventMask::SET_SELECTION_OWNER,
        )?
        .check()?;
        Ok(Self {
            x11,
            root,
            window,
            atoms,
        })
    }

    fn read(&self) -> Result<Option<(String, Option<String>)>, Failure> {
        let mut changed = false;
        while let Some(event) = self.x11.poll_for_event()? {
            changed |= matches!(event, Event::XfixesSelectionNotify(_));
        }
        if !changed {
            return Ok(None);
        }
        let Some(kinds) = self.ask(self.atoms.TARGETS)? else {
            return Ok(None);
        };
        let private = self
            .x11
            .intern_atom(true, PRIVATE.as_bytes())?
            .reply()?
            .atom;
        let kinds: Vec<u32> = kinds
            .as_chunks()
            .0
            .iter()
            .map(|bytes| u32::from_ne_bytes(*bytes))
            .collect();
        // 0 when no app ever named it.
        if (private != 0 && kinds.contains(&private)) || !kinds.contains(&self.atoms.UTF8_STRING) {
            return Ok(None);
        }
        let Some(text) = self.ask(self.atoms.UTF8_STRING)? else {
            return Ok(None);
        };
        let from = self.in_front().ok().flatten();
        Ok(String::from_utf8(text).ok().map(|text| (text, from)))
    }

    /// The clipboard as `kind`: `None` when the app that copied does not
    /// answer, or has too much and would hand it over in pieces.
    fn ask(&self, kind: u32) -> Result<Option<Vec<u8>>, Failure> {
        self.x11.convert_selection(
            self.window,
            self.atoms.CLIPBOARD,
            kind,
            self.atoms.MOONCAST,
            x11rb::CURRENT_TIME,
        )?;
        self.x11.flush()?;
        let asked = Instant::now();
        loop {
            match self.x11.poll_for_event()? {
                Some(Event::SelectionNotify(answer)) if answer.target == kind => {
                    if answer.property == x11rb::NONE {
                        return Ok(None);
                    }
                    break;
                },
                Some(_) => {},
                None if asked.elapsed() > PATIENCE => return Ok(None),
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
        let given = self
            .x11
            .get_property(
                true,
                self.window,
                self.atoms.MOONCAST,
                AtomEnum::ANY,
                0,
                LONGEST,
            )?
            .reply()?;
        // In pieces, its kind is another, `INCR`.
        let whole = given.bytes_after == 0 && [kind, AtomEnum::ATOM.into()].contains(&given.type_);
        Ok(whole.then_some(given.value))
    }

    /// The app of the window in front.
    fn in_front(&self) -> Result<Option<String>, Failure> {
        let active = self
            .x11
            .get_property(
                false,
                self.root,
                self.atoms._NET_ACTIVE_WINDOW,
                AtomEnum::WINDOW,
                0,
                1,
            )?
            .reply()?
            .value32()
            .and_then(|mut found| found.next());
        let Some(window) = active.filter(|window| *window != x11rb::NONE) else {
            return Ok(None);
        };
        let class = self
            .x11
            .get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64)?
            .reply()?
            .value;
        // Two names, each ended by a zero: the window's, then the app's.
        let name = class
            .split(|byte| *byte == 0)
            .rfind(|name| !name.is_empty());
        Ok(name.map(|name| String::from_utf8_lossy(name).into_owned()))
    }
}
