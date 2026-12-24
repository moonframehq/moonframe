//! Turn clicks and keys into changes to the model.

use {
    super::{
        desk::{Desk, Owner},
        model::SMALLEST,
        protocol::*,
    },
    meridian_layout::{Point, Rect, ScreenId, WindowId},
    std::time::{Duration, Instant},
    wayland_client::QueueHandle,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Press(Owner, String),
    Focus(u64),
    Cycle(bool),
    Screen(u64),
    SendBack,
    Split,
    CloseFocused,
    NextLook,
    /// An app that draws its own title bar asks for these.
    Drag(u64, Seat),
    Stretch(u64, Seat),
    Zoom(u64),
}

/// Something held by the pointer.
pub struct Grab {
    seat: Seat,
    kind: Kind,
    from: Point,
    delta: (i32, i32),
    released: bool,
    /// Sequences during the drag, how long the press took, and the longest
    /// one after it.
    steps: u32,
    first: Duration,
    worst: Duration,
    /// Steps that did not fit in a frame at 120 Hz.
    late: u32,
}

enum Kind {
    /// `tab` is a window to tear off once the pointer has really moved.
    Move {
        stack: WindowId,
        origin: Rect,
        tab: Option<u64>,
    },
    Resize {
        stack: WindowId,
        origin: Rect,
        wide: bool,
        tall: bool,
    },
    Pull {
        origin: i32,
    },
}

const TEAR: i32 = 12;
const FRAME: Duration = Duration::from_micros(8_333);

// xkbcommon keysyms.
const KEYS: &[(u32, u32, Action)] = &[
    (0xff09, ALT, Action::Cycle(false)),
    (0xff09, ALT | SHIFT, Action::Cycle(true)),
    (0xfe20, ALT | SHIFT, Action::Cycle(true)),
    (0x31, ALT, Action::Screen(0)),
    (0x32, ALT, Action::Screen(1)),
    (0x33, ALT, Action::Screen(2)),
    (0x34, ALT, Action::Screen(3)),
    (0x6d, ALT, Action::SendBack),
    (0xff54, ALT, Action::Split),
    (0x71, ALT, Action::CloseFocused),
    (0x6c, ALT, Action::NextLook),
];
const SHIFT: u32 = 1;
const ALT: u32 = 8;

impl Desk {
    pub fn bind_keys(&mut self, seat: &Seat, qh: &QueueHandle<Self>) {
        let Some(keys) = &self.keys else {
            return;
        };
        for (sym, modifiers, action) in KEYS {
            let modifiers = seat::Modifiers::from_bits_truncate(*modifiers);
            let key = keys.get_xkb_binding(seat, *sym, modifiers, qh, ());
            self.bound.push((key, action.clone(), false));
        }
    }

    pub fn press(&mut self) {
        if let Some((surface, x, y)) = &self.over
            && let Some((canvas, owner)) = self.surface_owner(surface)
            && let Some(name) = canvas.hit(*x, *y)
        {
            let action = Action::Press(owner, name.to_owned());
            self.actions.push(action);
        }
    }

    pub fn seat_input(&mut self, seat: &Seat, event: seat::Event) {
        if let seat::Event::PointerPosition { x, y } = event {
            self.at = Point::new(x, y);
        }
        let Some(grab) = self.grab.as_mut().filter(|g| g.seat == *seat) else {
            return;
        };
        match event {
            seat::Event::OpDelta { dx, dy } => grab.delta = (dx, dy),
            seat::Event::OpRelease => grab.released = true,
            _ => {},
        }
    }

    // Requests that start or end an operation belong in a manage sequence.
    pub fn act(&mut self) {
        for (key, _, enabled) in &mut self.bound {
            if !*enabled {
                key.enable();
                *enabled = true;
            }
        }
        for action in std::mem::take(&mut self.actions) {
            match action {
                Action::Focus(window) => self.model.select(window),
                Action::Cycle(back) => self.model.cycle(back),
                Action::Screen(i) if (i as usize) < self.config.screens.len() => {
                    self.model.show(ScreenId(i));
                },
                Action::Screen(_) => {},
                Action::SendBack => self.model.send_back(),
                Action::Split => {
                    let half = self.model.output().height * 2 / 5;
                    let to = if self.model.offset() == 0 {
                        half
                    } else {
                        0
                    };
                    self.model.pull(to);
                    self.model.let_go();
                },
                Action::CloseFocused => {
                    if let Some(id) = self.model.focused_window() {
                        self.ask_to_close(id);
                    }
                },
                Action::NextLook => self.next_look(),
                Action::Drag(window, seat) => {
                    self.model.select(window);
                    if let Some((stack, origin)) = self.frame_of(window) {
                        let tab = None;
                        self.start_grab(seat, Kind::Move { stack, origin, tab });
                    }
                },
                Action::Stretch(window, seat) => {
                    self.model.select(window);
                    if let Some((stack, origin)) = self.frame_of(window) {
                        let (wide, tall) = (true, true);
                        self.start_grab(seat, Kind::Resize {
                            stack,
                            origin,
                            wide,
                            tall,
                        });
                    }
                },
                Action::Zoom(window) => {
                    if let Some((stack, _)) = self.frame_of(window) {
                        self.model.zoom(stack);
                    }
                },
                Action::Press(owner, name) => self.pressed(owner, &name),
            }
        }
        self.drag();
    }

    fn frame_of(&self, window: u64) -> Option<(WindowId, Rect)> {
        let id = self.model.stack_of(window)?.id;
        Some((id, self.model.rect(id)?))
    }

    fn ask_to_close(&self, window: u64) {
        if let Some(client) = self.client(window) {
            client.window.close();
        }
    }

    fn hold(&mut self, kind: Kind) {
        // A quick click can be over before this sequence starts.
        if self.down
            && let Some(seat) = self.seats.first().cloned()
        {
            self.start_grab(seat, kind);
        }
    }

    fn start_grab(&mut self, seat: Seat, kind: Kind) {
        if self.grab.is_some() || !self.seats.contains(&seat) {
            return;
        }
        seat.op_start_pointer();
        self.grab = Some(Grab {
            seat,
            kind,
            from: self.at,
            delta: (0, 0),
            released: false,
            steps: 0,
            first: Duration::ZERO,
            worst: Duration::ZERO,
            late: 0,
        });
    }

    fn pressed(&mut self, owner: Owner, name: &str) {
        let (verb, rest) = name.split_once(':').unwrap_or((name, ""));
        match (owner, verb) {
            (_, "open" | "app") => self.open(rest),
            (_, "quit") => {
                self.quitting.get_or_insert_with(Instant::now);
                println!("quit");
                for client in &self.clients {
                    client.window.close();
                }
            },
            (_, "look") => self.next_look(),
            (Owner::Screen(id), "depth") => {
                if self.model.front() == ScreenId(id) {
                    self.model.send_back();
                } else {
                    self.model.show(ScreenId(id));
                }
            },
            (Owner::Screen(id), "pull") if self.model.front() == ScreenId(id) => {
                let origin = self.model.offset();
                self.hold(Kind::Pull { origin });
            },
            (Owner::Frame(id), _) => self.frame_pressed(id, verb, rest),
            _ => {},
        }
    }

    fn frame_pressed(&mut self, id: WindowId, verb: &str, rest: &str) {
        let (Some(stack), Some(origin)) = (self.model.stack(id), self.model.rect(id)) else {
            return;
        };
        // Tabs count from one, as the look sees them.
        let tab = rest
            .parse::<usize>()
            .ok()
            .and_then(|i| stack.members.get(i.checked_sub(1)?))
            .copied();
        let (active, many) = (stack.window(), stack.members.len() > 1);
        match (verb, tab) {
            ("close", Some(window)) => self.ask_to_close(window),
            ("tab", Some(window)) => {
                self.model.select(window);
                // Dragging the open tab moves the frame. Another one comes off.
                let tab = (many && window != active).then_some(window);
                self.hold(Kind::Move {
                    stack: id,
                    origin,
                    tab,
                });
            },
            ("zoom", _) => {
                self.model.select(active);
                self.model.zoom(id);
            },
            ("resize", _) => {
                self.model.select(active);
                self.hold(Kind::Resize {
                    stack: id,
                    origin,
                    wide: rest.contains('e'),
                    tall: rest.contains('s'),
                });
            },
            _ => {},
        }
    }

    fn drag(&mut self) {
        let Some(mut grab) = self.grab.take() else {
            return;
        };
        let (dx, dy) = grab.delta;
        match &mut grab.kind {
            Kind::Move { stack, origin, tab } => {
                if let Some(window) = *tab {
                    if dx.abs().max(dy.abs()) >= TEAR {
                        // The new frame's tab lands under the pointer.
                        let at = Point::new(grab.from.x + dx - 40, origin.y + dy);
                        if let Some(id) = self.model.tear(window, at) {
                            *stack = id;
                            *origin = Rect::new(at.x - dx, at.y - dy, origin.width, origin.height);
                        }
                        *tab = None;
                    }
                } else if (dx, dy) != (0, 0) {
                    self.model
                        .move_to(*stack, Point::new(origin.x + dx, origin.y + dy));
                }
                if grab.released
                    && self.look.stack
                    && (dx, dy) != (0, 0)
                    && let Some(onto) = self.model.tabs_at(self.at, *stack)
                {
                    self.model.join(*stack, onto);
                }
            },
            Kind::Resize {
                stack,
                origin,
                wide,
                tall,
            } => {
                let mut to = *origin;
                to.width += if *wide {
                    dx
                } else {
                    0
                };
                to.height += if *tall {
                    dy
                } else {
                    0
                };
                let (w, h) = self.model.content(to);
                self.model
                    .resize(*stack, (w.max(SMALLEST.0), h.max(SMALLEST.1)));
            },
            Kind::Pull { origin } => {
                self.model.pull(*origin + dy);
                if grab.released {
                    self.model.let_go();
                    println!("pull offset={}", self.model.offset());
                }
            },
        }
        if grab.released {
            grab.seat.op_end();
            let (first, worst) = (grab.first.as_micros(), grab.worst.as_micros());
            println!(
                "dragged steps={} press_us={first} worst_us={worst} late={}",
                grab.steps, grab.late
            );
        } else {
            self.grab = Some(grab);
        }
    }

    /// Count how long a drag's steps take. Each must fit in a frame.
    pub fn timed(&mut self, since: Instant) {
        if let Some(grab) = &mut self.grab {
            grab.steps += 1;
            let took = since.elapsed();
            // The press itself is a manage and a render sequence.
            if grab.steps <= 2 {
                grab.first += took;
            } else {
                grab.worst = grab.worst.max(took);
                grab.late += u32::from(took > FRAME);
            }
        }
    }

    pub fn resizing(&self) -> Option<WindowId> {
        match self.grab.as_ref()?.kind {
            Kind::Resize { stack, .. } => Some(stack),
            _ => None,
        }
    }

    pub fn drop_seat(&mut self, seat: &Seat) {
        if self.grab.as_ref().is_some_and(|g| g.seat == *seat) {
            self.grab = None;
        }
    }
}
