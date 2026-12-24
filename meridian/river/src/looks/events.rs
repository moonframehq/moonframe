//! Connect to River and turn its events into changes to the desk.

use {
    super::{
        canvas::Canvas,
        config::Config,
        desk::{Client, Desk, painter},
        images::ImageLoader,
        input::Action,
        model::Model,
        protocol::*,
    },
    meridian_layout::{Point, Rect},
    meridian_look::Look,
    rustix::{
        event::{PollFd, PollFlags, Timespec, poll},
        fs::inotify::{self, CreateFlags},
        io::Errno,
    },
    std::{
        io::{self, ErrorKind},
        mem::MaybeUninit,
        os::{fd::AsFd, unix::net::UnixStream},
        path::Path,
        time::{Duration, Instant},
    },
    wayland_client::{
        Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
        backend::WaylandError,
        delegate_noop, event_created_child,
        globals::{GlobalListContents, registry_queue_init},
    },
};

const LEFT: u32 = 0x110;
// An app that asks "save changes?" gets this long once the desktop quits.
const GRACE: Duration = Duration::from_secs(5);

type Failure = Box<dyn std::error::Error>;

pub fn run(desktop: &Path, folder: &Path) -> Result<(), Failure> {
    let config = Config::load(desktop)?;
    let look = Look::load(&folder.join(&config.look))?;
    // As in the other modes, only the supervisor's socket, never a default.
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let conn = Connection::from_socket(socket)?;
    let (globals, mut queue) = registry_queue_init::<Desk>(&conn)?;
    let qh = queue.handle();
    let wm: Manager = globals.bind(&qh, 2..=6, ())?;
    let compositor: wl_compositor::WlCompositor = globals.bind(&qh, 4..=6, ())?;
    let _seat: wl_seat::WlSeat = globals.bind(&qh, 1..=5, ())?;
    println!("bound version={} look={}", wm.version(), config.look);
    let starting = (0..config.apps.len())
        .filter(|i| config.apps[*i].start)
        .collect();
    let mut desk = Desk {
        model: Model::new(config.screens.len(), look.frame, look.bar),
        watch: inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?,
        folder: folder.to_path_buf(),
        look,
        painter: painter(),
        images: ImageLoader::new()?,
        cursor: Canvas::new(&compositor, &qh),
        compositor,
        shm: globals.bind(&qh, 1..=1, ())?,
        keys: globals.bind(&qh, 1..=3, ()).ok(),
        config,
        wm,
        starting,
        bound: Vec::new(),
        outputs: Vec::new(),
        seats: Vec::new(),
        pointer: None,
        over: None,
        at: Point::new(0, 0),
        actions: Vec::new(),
        grab: None,
        clients: Vec::new(),
        backdrops: Vec::new(),
        panel: None,
        children: Vec::new(),
        next: 0,
        focus: None,
        placed: Vec::new(),
        down: false,
        minute: Desk::time().0,
        quitting: None,
        stopping: false,
        finished: false,
        unavailable: false,
    };
    desk.create_surfaces(&qh);
    desk.follow(&desk.config.look);
    desk.paint_cursor(&qh);
    dispatch(&mut queue, &mut desk)?;
    if desk.unavailable {
        return Err("River already has a window manager".into());
    }
    Ok(())
}

fn would_block(err: &WaylandError) -> bool {
    matches!(err, WaylandError::Io(e) if e.kind() == ErrorKind::WouldBlock)
}

/// One thread waits for River, a changed look, or the next minute.
fn dispatch(queue: &mut EventQueue<Desk>, desk: &mut Desk) -> Result<(), Failure> {
    loop {
        queue.dispatch_pending(desk)?;
        let blocked = match queue.flush() {
            Ok(()) => false,
            Err(err) if would_block(&err) => true,
            Err(err) => return Err(err.into()),
        };
        if desk.finished && !blocked {
            return Ok(());
        }
        // Nothing waits, so get a hidden screen ready before it is pulled out.
        if !blocked && !desk.finished && desk.paint_hidden(&queue.handle()) {
            continue;
        }
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let (_, left) = Desk::time();
        let wait = match desk.quitting {
            Some(_) if !desk.stopping => 1,
            _ => left,
        };
        let interest = if blocked {
            PollFlags::IN | PollFlags::OUT
        } else {
            PollFlags::IN
        };
        let mut fds = [
            PollFd::new(&*queue, interest),
            PollFd::new(&desk.watch, PollFlags::IN),
            PollFd::new(&desk.images, PollFlags::IN),
        ];
        let timeout = Timespec {
            tv_sec: wait as i64,
            tv_nsec: 0,
        };
        match poll(&mut fds, Some(&timeout)) {
            Ok(_) | Err(Errno::INTR) => {},
            Err(err) => return Err(err.into()),
        }
        let (river, changed, loaded) = (
            fds[0].revents(),
            !fds[1].revents().is_empty(),
            !fds[2].revents().is_empty(),
        );
        if river.contains(PollFlags::IN) {
            match guard.read() {
                Ok(_) => {},
                Err(err) if would_block(&err) => {},
                Err(err) => return Err(err.into()),
            }
        } else {
            drop(guard);
            if river.intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL) {
                return Err("River disconnected".into());
            }
        }
        if loaded && desk.finish_images(&queue.handle()) {
            desk.wm.manage_dirty();
        }
        if changed {
            drain(desk);
            let name = desk.config.look.clone();
            if desk.wear(&name) {
                desk.paint_cursor(&queue.handle());
                desk.wm.manage_dirty();
            }
        }
        desk.tick();
    }
}

/// Forget queued file events. Many of them still mean one reload.
fn drain(desk: &Desk) {
    let mut space = [MaybeUninit::uninit(); 4_096];
    let mut reader = inotify::Reader::new(&desk.watch, &mut space);
    while reader.next().is_ok() {}
}

impl Desk {
    fn tick(&mut self) {
        if self.finished {
            return;
        }
        let (minute, _) = Self::time();
        if self.minute != minute {
            self.minute = minute;
            self.reap();
            self.wm.manage_dirty();
        }
        if self.quitting.is_some_and(|since| since.elapsed() >= GRACE) {
            self.stop();
        }
    }

    fn stop(&mut self) {
        if !self.stopping {
            self.stopping = true;
            self.wm.stop();
            println!("stop");
        }
    }

    fn finish(&mut self) {
        for client in self.clients.drain(..) {
            client.destroy();
        }
        for backdrop in self.backdrops.drain(..) {
            backdrop.node.destroy();
            backdrop.shell.destroy();
            backdrop.canvas.surface.destroy();
        }
        if let Some(panel) = self.panel.take() {
            panel.node.destroy();
            panel.shell.destroy();
            panel.canvas.surface.destroy();
        }
        for (key, ..) in self.bound.drain(..) {
            key.destroy();
        }
        for (output, _) in self.outputs.drain(..) {
            output.destroy();
        }
        for seat in self.seats.drain(..) {
            seat.destroy();
        }
        self.wm.destroy();
        self.finished = true;
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Desk {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

// keep-sorted start
delegate_noop!(Desk: ignore Decoration);
delegate_noop!(Desk: ignore Node);
delegate_noop!(Desk: ignore ShellSurface);
delegate_noop!(Desk: ignore wl_compositor::WlCompositor);
delegate_noop!(Desk: ignore wl_region::WlRegion);
delegate_noop!(Desk: ignore wl_shm::WlShm);
delegate_noop!(Desk: ignore wl_shm_pool::WlShmPool);
delegate_noop!(Desk: ignore wl_surface::WlSurface);
delegate_noop!(Desk: Keys);
// keep-sorted end

impl Dispatch<wl_buffer::WlBuffer, ()> for Desk {
    fn event(
        _: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Its only event says the compositor is done with it.
        buffer.destroy();
    }
}

impl Dispatch<Manager, ()> for Desk {
    event_created_child!(Desk, Manager, [
        manager::EVT_OUTPUT_OPCODE => (Output, ()),
        manager::EVT_SEAT_OPCODE => (Seat, ()),
        manager::EVT_WINDOW_OPCODE => (Window, ()),
    ]);

    fn event(
        s: &mut Self,
        wm: &Manager,
        event: manager::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use manager::Event::*;
        match event {
            Output { id } => s.outputs.push((id, Rect::new(0, 0, 0, 0))),
            Seat { id } => {
                s.bind_keys(&id, qh);
                s.seats.push(id);
                s.focus = None;
            },
            Window { id } => {
                s.next += 1;
                s.clients.push(Client {
                    id: s.next,
                    node: id.get_node(qh, ()),
                    window: id,
                    title: String::new(),
                    app_id: String::new(),
                    app: None,
                    placed: false,
                    proposed: None,
                    actual: None,
                    // River considers new windows shown until they are hidden.
                    shown: true,
                    frame: None,
                    drawn: None,
                });
            },
            ManageStart => {
                let start = Instant::now();
                s.manage();
                wm.manage_finish();
                s.timed(start);
            },
            RenderStart => {
                let start = Instant::now();
                s.render(qh);
                wm.render_finish();
                s.timed(start);
                if s.quitting.is_some() && s.clients.is_empty() {
                    s.stop();
                }
            },
            Finished | Unavailable => {
                s.unavailable = matches!(event, Unavailable);
                s.finish();
                println!("finished");
            },
            _ => {},
        }
    }
}

impl Dispatch<Output, ()> for Desk {
    fn event(
        s: &mut Self,
        output: &Output,
        event: output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            output::Event::Dimensions { width, height } => {
                if let Some((_, r)) = s.outputs.iter_mut().find(|(o, _)| o == output) {
                    (r.width, r.height) = (width, height);
                    println!("output size={width}x{height}");
                }
            },
            output::Event::Removed => {
                s.outputs.retain(|(o, _)| o != output);
                output.destroy();
            },
            _ => {},
        }
    }
}

impl Dispatch<Seat, ()> for Desk {
    fn event(
        s: &mut Self,
        seat: &Seat,
        event: seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            // A press on a frame picks one of its tabs, which may not be this one.
            seat::Event::WindowInteraction { .. } if s.over.is_some() => {},
            seat::Event::WindowInteraction { window } => {
                if let Some(client) = s.clients.iter().find(|c| c.window == window) {
                    s.actions.push(Action::Focus(client.id));
                }
            },
            seat::Event::Removed => {
                s.drop_seat(seat);
                s.seats.retain(|other| other != seat);
                seat.destroy();
            },
            other => s.seat_input(seat, other),
        }
    }
}

impl Dispatch<Window, ()> for Desk {
    fn event(
        s: &mut Self,
        window: &Window,
        event: window::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use window::Event::*;
        let Some(i) = s.clients.iter().position(|c| c.window == *window) else {
            return;
        };
        let client = &mut s.clients[i];
        match event {
            AppId { app_id } => client.app_id = app_id.unwrap_or_default(),
            Title { title } => client.title = title.unwrap_or_default(),
            Dimensions { width, height } => {
                if client.actual.is_none() {
                    println!("map {} at={width}x{height}", client.app_id);
                }
                client.actual = Some((width, height));
                client.proposed = None;
            },
            PointerMoveRequested { seat } => s.actions.push(Action::Drag(client.id, seat)),
            PointerResizeRequested { seat, .. } => {
                s.actions.push(Action::Stretch(client.id, seat));
            },
            MaximizeRequested | UnmaximizeRequested => {
                s.actions.push(Action::Zoom(client.id));
            },
            Closed => {
                let client = s.clients.remove(i);
                s.model.close(client.id);
                println!("closed {}", client.app_id);
                client.destroy();
                s.reap();
            },
            _ => {},
        }
    }
}

impl Dispatch<Key, ()> for Desk {
    fn event(
        s: &mut Self,
        key: &Key,
        event: key::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let key::Event::Pressed = event
            && let Some((_, action, _)) = s.bound.iter().find(|(k, ..)| k == key)
        {
            s.actions.push(action.clone());
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Desk {
    fn event(
        s: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(can),
        } = event
            && can.contains(wl_seat::Capability::Pointer)
            && s.pointer.is_none()
        {
            s.pointer = Some(seat.get_pointer(qh, ()));
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Desk {
    fn event(
        s: &mut Self,
        pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_pointer::{ButtonState, Event::*};
        match event {
            Enter {
                serial,
                surface,
                surface_x,
                surface_y,
            } => {
                pointer.set_cursor(serial, Some(&s.cursor.surface), 1, 1);
                s.over = Some((surface, surface_x, surface_y));
            },
            Leave { .. } => s.over = None,
            Motion {
                surface_x,
                surface_y,
                ..
            } => {
                if let Some((_, x, y)) = &mut s.over {
                    (*x, *y) = (surface_x, surface_y);
                }
            },
            Button {
                button: LEFT,
                state: WEnum::Value(state),
                ..
            } => {
                s.down = state == ButtonState::Pressed;
                if s.down {
                    s.press();
                    s.wm.manage_dirty();
                }
            },
            _ => {},
        }
    }
}
