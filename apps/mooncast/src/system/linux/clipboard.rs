//! The clipboard, over X11: the X server says when it changes, so nothing is
//! asked of other apps until then. On a Wayland desktop XWayland passes on
//! what native apps copy.

use {
    std::{
        cell::{Cell, RefCell},
        thread,
        time::{Duration, Instant},
    },
    x11rb::{
        connection::Connection as _,
        protocol::{
            Event,
            xfixes::{ConnectionExt as _, SelectionEventMask},
            xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, Timestamp, WindowClass},
        },
        rust_connection::RustConnection,
    },
};

type Failure = Box<dyn std::error::Error>;

/// How long the app that copied may take to hand it over.
const PATIENCE: Duration = Duration::from_millis(300);
/// How many copies in a row, each made while the last was read, are read
/// before the rest is left.
const TRIES: usize = 5;
/// Places for answers: far more than an app can be late by.
const PLACES: usize = 16;
/// Text kept at most, in the X server's units of four bytes.
const LONGEST: u32 = 256 * 1024 / 4;
/// What password managers mark a password with.
const PRIVATE: &str = "x-kde-passwordManagerHint";

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        // keep-sorted start
        _NET_ACTIVE_WINDOW,
        CLIPBOARD,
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
    /// Where answers are put, one place an ask, in turn: an app that answers
    /// late writes over no other's.
    places: Vec<u32>,
    asked: Cell<usize>,
    /// When something was copied that is still to be read.
    copied: Cell<Option<Timestamp>>,
}

impl Listener {
    fn new() -> Result<Self, Failure> {
        let (x11, screen) = x11rb::connect(None)?;
        let root = x11.setup().roots.get(screen).ok_or("no screen")?.root;
        let atoms = Atoms::new(&x11)?.reply()?;
        let places: Vec<_> = (0..PLACES)
            .map(|at| x11.intern_atom(false, format!("MOONCAST_{at}").as_bytes()))
            .collect::<Result<_, _>>()?;
        let places = places
            .into_iter()
            .map(|asked| Ok(asked.reply()?.atom))
            .collect::<Result<_, Failure>>()?;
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
            places,
            asked: Cell::new(0),
            copied: Cell::new(None),
        })
    }

    fn read(&self) -> Result<Option<(String, Option<String>)>, Failure> {
        while let Some(event) = self.x11.poll_for_event()? {
            self.note(&event);
        }
        // One copied while another was read is read in its turn, not taken
        // for the first: it may be private.
        for _ in 0..TRIES {
            let Some(copied) = self.copied.take() else {
                return Ok(None);
            };
            let found = self.read_from(copied)?;
            if self.copied.get().is_none() {
                return Ok(found);
            }
        }
        Ok(None)
    }

    /// Notes when `event` says that something was copied.
    fn note(&self, event: &Event) {
        if let Event::XfixesSelectionNotify(change) = event {
            self.copied.set(Some(change.timestamp));
        }
    }

    /// What was copied at `copied`.
    fn read_from(&self, copied: Timestamp) -> Result<Option<(String, Option<String>)>, Failure> {
        let Some(kinds) = self.ask(self.atoms.TARGETS, copied)? else {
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
        let Some(text) = self.ask(self.atoms.UTF8_STRING, copied)? else {
            return Ok(None);
        };
        let from = self.in_front().ok().flatten();
        Ok(String::from_utf8(text).ok().map(|text| (text, from)))
    }

    /// The clipboard as `kind`: `None` when the app that copied does not
    /// answer, has too much and would hand it over in pieces, or is no longer
    /// the one that copied last. The server tells of a change before the app
    /// that made it can answer, so an answer with none before it is from the
    /// app that was asked.
    fn ask(&self, kind: u32, copied: Timestamp) -> Result<Option<Vec<u8>>, Failure> {
        let turn = self.asked.replace(self.asked.get().wrapping_add(1));
        let place = self.places[turn % PLACES];
        self.x11
            .convert_selection(self.window, self.atoms.CLIPBOARD, kind, place, copied)?;
        self.x11.flush()?;
        let asked = Instant::now();
        loop {
            match self.x11.poll_for_event()? {
                // One to an earlier question, come late, names its place.
                Some(Event::SelectionNotify(answer)) if answer.property == place => break,
                Some(Event::SelectionNotify(answer))
                    if answer.property == x11rb::NONE
                        && answer.target == kind
                        && answer.time == copied =>
                {
                    return Ok(None);
                },
                Some(event) => {
                    self.note(&event);
                    if self.copied.get().is_some() {
                        return Ok(None);
                    }
                },
                None if asked.elapsed() > PATIENCE => return Ok(None),
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
        let given = self
            .x11
            .get_property(true, self.window, place, AtomEnum::ANY, 0, LONGEST)?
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

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
