//! Two apps that copy, one while what the other copied is read. They need an
//! X server: `xvfb-run cargo test -p mooncast -- --ignored`.

#![allow(clippy::unwrap_used)]

use {
    super::*,
    x11rb::{
        protocol::xproto::{EventMask, PropMode, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent},
        wrapper::ConnectionExt as _,
    },
};

/// An app with something on the clipboard.
struct App {
    x11: RustConnection,
    window: u32,
    atoms: Atoms,
    private: u32,
}

impl App {
    fn new() -> Self {
        let (x11, screen) = x11rb::connect(None).unwrap();
        let root = x11.setup().roots[screen].root;
        let atoms = Atoms::new(&x11).unwrap().reply().unwrap();
        let hint = x11.intern_atom(false, PRIVATE.as_bytes()).unwrap();
        let private = hint.reply().unwrap().atom;
        let window = x11.generate_id().unwrap();
        let (class, look) = (WindowClass::INPUT_ONLY, CreateWindowAux::new());
        x11.create_window(0, window, root, 0, 0, 1, 1, 0, class, 0, &look)
            .unwrap()
            .check()
            .unwrap();
        Self {
            x11,
            window,
            atoms,
            private,
        }
    }

    fn copy(&self) {
        self.x11
            .set_selection_owner(self.window, self.atoms.CLIPBOARD, x11rb::CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap();
    }

    /// Answers requests with `text`, marked `private` or not, until it is not
    /// asked for a while. `before` runs ahead of handing over either what
    /// kinds it has (`true`) or the text.
    fn serve(&self, text: &str, private: bool, before: impl Fn(bool)) {
        let quiet = Duration::from_millis(600);
        let mut asked = Instant::now();
        while asked.elapsed() < quiet {
            let Some(Event::SelectionRequest(ask)) = self.x11.poll_for_event().unwrap() else {
                thread::sleep(Duration::from_millis(1));
                continue;
            };
            asked = Instant::now();
            let (from, to) = (ask.requestor, ask.property);
            before(ask.target == self.atoms.TARGETS);
            if ask.target == self.atoms.TARGETS {
                let mut kinds = vec![self.atoms.UTF8_STRING];
                kinds.extend(private.then_some(self.private));
                self.x11
                    .change_property32(PropMode::REPLACE, from, to, AtomEnum::ATOM, &kinds)
                    .unwrap();
            } else {
                let kind = self.atoms.UTF8_STRING;
                self.x11
                    .change_property8(PropMode::REPLACE, from, to, kind, text.as_bytes())
                    .unwrap();
            }
            let answer = SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: ask.time,
                requestor: from,
                selection: ask.selection,
                target: ask.target,
                property: to,
            };
            self.x11
                .send_event(false, from, EventMask::NO_EVENT, answer)
                .unwrap();
            self.x11.flush().unwrap();
        }
    }
}

fn read(listener: &Listener) -> Option<String> {
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_millis(400) {
        if let Some((text, _)) = listener.read().unwrap() {
            return Some(text);
        }
        thread::sleep(Duration::from_millis(5));
    }
    None
}

/// In one test: they share the server's one clipboard.
#[test]
#[ignore = "needs an X server"]
fn a_copy_is_read_whole_or_not_at_all() {
    let listener = Listener::new().unwrap();

    let plain = App::new();
    plain.copy();
    thread::scope(|scope| {
        scope.spawn(|| plain.serve("plain", false, |_| {}));
        assert_eq!(read(&listener).as_deref(), Some("plain"));
    });

    // Seen not to be private; a password is copied as that is told, so that
    // the text asked for next is the password's, or once the text is asked for.
    for at_kinds in [true, false] {
        let (first, manager) = (App::new(), App::new());
        first.copy();
        thread::scope(|scope| {
            scope.spawn(|| {
                first.serve("first", false, |kinds| {
                    if kinds == at_kinds {
                        manager.copy();
                    }
                });
            });
            scope.spawn(|| manager.serve("password", true, |_| {}));
            assert_eq!(read(&listener), None);
        });
    }

    // The same with nothing private about the second: it is the one read.
    let (first, second) = (App::new(), App::new());
    first.copy();
    thread::scope(|scope| {
        scope.spawn(|| {
            first.serve("first", false, |kinds| {
                if !kinds {
                    second.copy();
                }
            })
        });
        scope.spawn(|| second.serve("second", false, |_| {}));
        assert_eq!(read(&listener).as_deref(), Some("second"));
    });
}
