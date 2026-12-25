use std::{
    io,
    os::{fd::AsFd, unix::net::UnixStream},
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry,
};

// keep-sorted start
mod desktop;
mod pull;
// keep-sorted end

pub(super) mod protocol {
    use wayland_client::{self, protocol::*};
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("river-window-management-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("river-window-management-v1.xml");
}

use meridian_layout::{Layout, Rect, ScreenId, WindowId};
use protocol::{
    river_node_v1::RiverNodeV1 as Node,
    river_output_v1::{self as output, RiverOutputV1 as Output},
    river_seat_v1::{self as seat, RiverSeatV1 as Seat},
    river_window_manager_v1::{self as manager, RiverWindowManagerV1 as Manager},
    river_window_v1::{self as window, RiverWindowV1 as Window},
};

pub(super) fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mode = args.next();
    let desktop = mode.as_deref() == Some("--desktop".as_ref());
    let control = desktop.then(desktop::control).transpose()?;
    // The supervisor supplies an already connected, nested socket on stdin.
    // Never resolve WAYLAND_DISPLAY, WAYLAND_SOCKET or a default display.
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    let peer = socket.peer_addr()?;
    let screens = mode.as_deref() == Some("--screens".as_ref());
    let studio = mode.as_deref() == Some("--studio-smoke".as_ref());
    let option = args.next();
    let sleeve = screens && option.as_deref() == Some("--sleeve".as_ref());
    if (option.is_some() && !sleeve)
        || args.next().is_some()
        || (mode.is_some() && !screens && !studio && !desktop)
    {
        return Err("expected --desktop, --screens [--sleeve] or --studio-smoke".into());
    }
    let conn = Connection::from_socket(socket)?;
    let (globals, mut queue) = registry_queue_init::<Session>(&conn)?;
    let wm: Manager = globals.bind(&queue.handle(), 2..=6, ())?;
    println!(
        "bound {} version={}",
        Manager::interface().name,
        wm.version()
    );
    let studio = if studio {
        let display = peer
            .as_pathname()
            .filter(|p| p.is_absolute())
            .ok_or("missing nested socket")?;
        Some(crate::studio::Worker::new(display)?)
    } else {
        None
    };
    let mut session = Session {
        screens,
        sleeve,
        studio,
        ..Session::default()
    };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        if let Some(control) = control {
            return desktop::dispatch(&mut queue, &mut session, &wm, control);
        }
        while !session.finished {
            queue.blocking_dispatch(&mut session)?;
        }
        conn.flush()?;
        Ok(())
    })();
    // The compositor is finished before we wait for any child cleanup.
    if let Some(worker) = session.studio.take() {
        worker.finish()?;
    }
    result?;
    if session.unavailable {
        return Err("River already has a window manager".into());
    }
    Ok(())
}

#[derive(Default)]
struct Session {
    screens: bool,
    sleeve: bool,
    studio: Option<crate::studio::Worker>,
    pull: pull::Pull,
    desktop: desktop::State,
    outputs: Vec<(Output, Rect)>,
    seats: Vec<Seat>,
    windows: Vec<Client>,
    next_id: u64,
    layout: Option<Layout>,
    requested: Option<WindowId>,
    needs_layout: bool,
    needs_render: bool,
    stopping: bool,
    finished: bool,
    unavailable: bool,
}

struct Client {
    id: WindowId,
    screen: ScreenId,
    shown: bool,
    window: Window,
    node: Node,
    needs_capabilities: bool,
    proposed: Option<(i32, i32)>,
    actual: Option<(i32, i32)>,
    mapped: bool,
}

impl Client {
    fn destroy(self) {
        self.node.destroy();
        self.window.destroy();
    }
}

const STUDIO: ScreenId = ScreenId(2);
const DESK: ScreenId = ScreenId(1);

fn tile(width: i32, height: i32, index: usize, count: usize) -> Rect {
    // Round boundaries, not widths, so the final column takes the remainder.
    let edge = |i: usize| (i as i64 * i64::from(width) / count as i64) as i32;
    let x = edge(index);
    Rect::new(x, 0, (edge(index + 1) - x).max(1), height)
}

impl Session {
    fn manage(&mut self) {
        // Resolve creation IDs after River has delivered this sequence's
        // window and closed events. The supervisor owns desk membership.
        if let Some(focus) = self.desktop.apply(&self.windows, self.layout.as_mut()) {
            self.requested = Some(focus);
            self.needs_layout = true;
        }
        let rebuild = std::mem::take(&mut self.needs_layout);
        if rebuild {
            for client in &mut self.windows {
                if std::mem::take(&mut client.needs_capabilities) {
                    client
                        .window
                        .set_capabilities(window::Capabilities::empty());
                }
            }
        }
        let Some(&(_, bounds)) = self.outputs.first() else {
            if let Some(layout) = &mut self.layout {
                self.pull.cancel(layout);
            }
            self.pull.enable(false);
            self.needs_render = true;
            for seat in &self.seats {
                seat.clear_focus();
            }
            return;
        };
        let layout = self.layout.get_or_insert_with(|| Layout::new(bounds));
        if rebuild {
            if layout.resize_output(bounds) {
                self.pull.cancel(layout);
            }
            let mut populated = 0;
            for screen in [DESK, STUDIO] {
                // Keep the creation-ordered client list intact for tracing
                // and restoration. Only visible clients occupy layout slots.
                let visible = |w: &Client| w.screen == screen && !self.desktop.hidden(w.id);
                let count = self.windows.iter().filter(|w| visible(w)).count();
                if count == 0 {
                    if layout.remove_screen(screen) {
                        self.pull.cancel(layout);
                    }
                    continue;
                }
                populated += 1;
                layout.add_screen(screen);
                for (i, client) in self.windows.iter_mut().filter(|w| visible(w)).enumerate() {
                    let rect = tile(bounds.width, bounds.height, i, count);
                    if layout.window_rect(client.id).is_none() {
                        layout.add_window(client.screen, client.id, rect);
                    } else {
                        layout.set_window_rect(client.id, rect);
                    }
                    let size = (rect.width, rect.height);
                    if client.proposed != Some(size) {
                        client.window.propose_dimensions(size.0, size.1);
                        client.proposed = Some(size);
                        println!("propose id={} size={}x{}", client.id.0, size.0, size.1);
                    }
                }
            }
            self.pull.enable(populated == 2);
        }
        let moved = self.pull.manage(layout);
        if !rebuild && !moved {
            return;
        }
        self.needs_render = true;
        if let Some(id) = layout.focused()
            && !layout
                .visible_screens()
                .any(|s| layout.visible_windows(s.id).any(|v| v.id == id))
        {
            layout.clear_focus();
        }
        if !rebuild && layout.focused().is_some() {
            return;
        }
        if let Some(id) = self.requested.take() {
            layout.focus(id);
        }
        if layout.focused().is_none() {
            let top = layout
                .visible_screens()
                .rev()
                .find_map(|s| layout.visible_windows(s.id).next_back().map(|w| w.id));
            if let Some(id) = top {
                layout.focus(id);
            }
        }
        let focus = self.windows.iter().find(|w| Some(w.id) == layout.focused());
        for seat in &self.seats {
            if let Some(client) = focus {
                seat.focus_window(&client.window);
                println!("focus id={}", client.id.0);
            } else {
                seat.clear_focus();
                println!("focus cleared");
            }
        }
    }

    fn render(&mut self) {
        if !std::mem::take(&mut self.needs_render) {
            return;
        }
        if self.outputs.is_empty() {
            for client in &mut self.windows {
                client.window.hide();
                client.shown = false;
            }
            return;
        }
        let Some(layout) = &self.layout else {
            return;
        };
        // An empty River clip disables clipping. Hide fully covered clients.
        for client in &mut self.windows {
            if client.shown
                && (self.desktop.hidden(client.id)
                    || !layout.visible_screens().any(|s| s.id == client.screen))
            {
                client.window.hide();
                client.shown = false;
            }
        }
        for view in layout
            .visible_screens()
            .flat_map(|s| layout.visible_windows(s.id))
        {
            // Creation IDs increase monotonically. Focus changes M01 stacking
            // order only, so a pointer frame needs no per-view linear scan.
            let Ok(index) = self.windows.binary_search_by_key(&view.id, |w| w.id) else {
                continue;
            };
            let client = &mut self.windows[index];
            let Some((width, height)) = client.actual else {
                continue;
            };
            let r = view.rect;
            let c = view.clip;
            client.node.set_position(r.x, r.y);
            client
                .window
                .set_clip_box(c.x - r.x, c.y - r.y, c.width, c.height);
            client.node.place_top();
            if !client.shown {
                client.window.show();
                client.shown = true;
            }
            let action = if client.mapped {
                "update"
            } else {
                "map"
            };
            client.mapped = true;
            println!(
                "{action} id={} at={},{} actual={width}x{height} clip={}x{}",
                client.id.0, r.x, r.y, c.width, c.height
            );
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Session {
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

impl Dispatch<Manager, ()> for Session {
    event_created_child!(Session, Manager, [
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
                if s.screens {
                    s.pull.bind(&id, qh);
                }
                s.seats.push(id);
                s.needs_layout = true;
            },
            Window { id } => {
                s.needs_layout = true;
                s.next_id += 1;
                let key = WindowId(s.next_id);
                // Studio mode preserves focus on every new map, regardless of
                // app_id. A seat interaction still selects any visible window.
                if (s.studio.is_none() && !s.sleeve) || s.windows.is_empty() {
                    s.requested = Some(key);
                }
                if let Some(worker) = &mut s.studio {
                    worker.launch_once();
                }
                s.windows.push(Client {
                    id: key,
                    screen: if s.screens {
                        let desk = s.windows.iter().filter(|w| w.screen == DESK).count();
                        if desk > s.windows.len() - desk {
                            STUDIO
                        } else {
                            DESK
                        }
                    } else {
                        DESK
                    },
                    // River considers new windows shown until explicitly hidden.
                    shown: true,
                    node: id.get_node(qh, ()),
                    window: id,
                    needs_capabilities: true,
                    actual: None,
                    proposed: None,
                    mapped: false,
                });
                println!("new id={}", key.0);
            },
            ManageStart => {
                s.manage();
                wm.manage_finish();
                println!("manage_finish windows={}", s.windows.len());
            },
            RenderStart => {
                s.render();
                wm.render_finish();
                println!("render_finish windows={}", s.windows.len());
                if !s.stopping && s.next_id != 0 && s.windows.is_empty() {
                    s.stopping = true;
                    wm.stop();
                    println!("stop");
                }
            },
            Finished | Unavailable => {
                s.unavailable = matches!(event, Unavailable);
                for w in s.windows.drain(..) {
                    w.destroy();
                }
                for (o, _) in s.outputs.drain(..) {
                    o.destroy();
                }
                for seat in s.seats.drain(..) {
                    s.pull.remove(&seat);
                    seat.destroy();
                }
                wm.destroy();
                s.finished = true;
                if !s.unavailable {
                    println!("finished");
                }
            },
            _ => {},
        }
    }
}

wayland_client::delegate_noop!(Session: ignore Node);

impl Dispatch<Output, ()> for Session {
    fn event(
        s: &mut Self,
        output: &Output,
        event: output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((_, r)) = s.outputs.iter_mut().find(|(o, _)| o == output) else {
            return;
        };
        match event {
            output::Event::Position { x, y } => {
                s.needs_layout = true;
                r.x = x;
                r.y = y;
            },
            output::Event::Dimensions { width, height } => {
                s.needs_layout = true;
                r.width = width;
                r.height = height;
                println!("output size={width}x{height}");
            },
            output::Event::Removed => {
                s.needs_layout = true;
                s.outputs.retain(|(o, _)| o != output);
                output.destroy();
            },
            _ => {},
        }
    }
}

impl Dispatch<Seat, ()> for Session {
    fn event(
        s: &mut Self,
        seat: &Seat,
        event: seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            seat::Event::WindowInteraction { window } => {
                let target = s.windows.iter().find(|w| w.window == window);
                if target.is_some_and(|w| s.desktop.hidden(w.id)) {
                    return;
                }
                // In the sleeve lab the exposed deck is a pointer tool. Keep
                // typing in the visible front tile while borrowing its clip.
                if s.sleeve
                    && target.is_some_and(|w| w.screen == STUDIO)
                    && s.layout
                        .as_ref()
                        .is_some_and(|l| l.front() == Some(DESK) && l.dragging())
                {
                    return;
                }
                s.needs_layout = true;
                s.requested = target.map(|w| w.id);
            },
            seat::Event::Removed => {
                s.pull.remove(seat);
                s.seats.retain(|other| other != seat);
                seat.destroy();
            },
            other => s.pull.input(seat, other),
        }
    }
}

impl Dispatch<Window, ()> for Session {
    fn event(
        s: &mut Self,
        window: &Window,
        event: window::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(i) = s.windows.iter().position(|w| &w.window == window) else {
            return;
        };
        match event {
            window::Event::Dimensions { width, height } => {
                s.needs_render = true;
                s.windows[i].actual = Some((width, height));
            },
            window::Event::FullscreenRequested { .. } => {
                println!("decline fullscreen id={}", s.windows[i].id.0);
            },
            window::Event::Closed => {
                s.needs_layout = true;
                let client = s.windows.remove(i);
                s.desktop.closed(client.id);
                if let Some(layout) = &mut s.layout {
                    layout.remove_window(client.id);
                }
                if s.requested == Some(client.id) {
                    s.requested = None;
                }
                println!("closed id={} mapped={}", client.id.0, client.mapped);
                client.destroy();
            },
            _ => {},
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_width_partitions_cover_the_output() {
        for count in 1..=17 {
            let mut x = 0;
            for i in 0..count {
                let r = tile(1279, 720, i, count);
                assert_eq!(r.x, x);
                assert_eq!(r.height, 720);
                assert!(r.width > 0);
                x += r.width;
            }
            assert_eq!(x, 1279);
        }
    }

    #[test]
    fn layout_translates_tiles_and_preserves_focus_order() {
        let mut layout = Layout::new(Rect::new(-1280, 50, 1280, 720));
        layout.add_screen(DESK);
        for i in 0..2 {
            let id = WindowId(i as u64 + 1);
            layout.add_window(DESK, id, tile(1280, 720, i, 2));
            layout.focus(id);
        }
        let top = layout.visible_windows(DESK).next_back();
        assert_eq!(top.map(|v| v.rect), Some(Rect::new(-640, 50, 640, 720)));
        layout.remove_window(WindowId(2));
        assert_eq!(layout.focused(), None);
        assert_eq!(
            layout.visible_windows(DESK).next_back().map(|v| v.id),
            Some(WindowId(1))
        );
    }
}
