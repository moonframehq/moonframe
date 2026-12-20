use std::{
    io,
    os::{fd::AsFd, unix::net::UnixStream},
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry,
};

mod protocol {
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
    // The supervisor supplies an already connected, nested socket on stdin.
    // Never resolve WAYLAND_DISPLAY, WAYLAND_SOCKET or a default display.
    let socket = UnixStream::from(io::stdin().as_fd().try_clone_to_owned()?);
    socket.peer_addr()?;
    let conn = Connection::from_socket(socket)?;
    let (globals, mut queue) = registry_queue_init::<Session>(&conn)?;
    let wm: Manager = globals.bind(&queue.handle(), 2..=6, ())?;
    println!(
        "bound {} version={}",
        Manager::interface().name,
        wm.version()
    );
    let mut session = Session::default();
    while !session.finished {
        queue.blocking_dispatch(&mut session)?;
    }
    conn.flush()?;
    if session.unavailable {
        return Err("River already has a window manager".into());
    }
    Ok(())
}

#[derive(Default)]
struct Session {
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

const DESK: ScreenId = ScreenId(1);

fn tile(width: i32, height: i32, index: usize, count: usize) -> Rect {
    // Round boundaries, not widths, so the final column takes the remainder.
    let edge = |i: usize| (i as i64 * i64::from(width) / count as i64) as i32;
    let x = edge(index);
    Rect::new(x, 0, (edge(index + 1) - x).max(1), height)
}

impl Session {
    fn manage(&mut self) {
        // River also schedules sequences for e.g. title changes. Acknowledge
        // those without restacking windows or issuing more focus requests.
        if !std::mem::take(&mut self.needs_layout) {
            return;
        }
        self.needs_render = true;
        // River defaults to advertising all controls. Set policy in the first
        // manage sequence, even if there is no output to configure yet.
        for client in &mut self.windows {
            if std::mem::take(&mut client.needs_capabilities) {
                client
                    .window
                    .set_capabilities(window::Capabilities::empty());
            }
        }
        let Some(&(_, bounds)) = self.outputs.first() else {
            for seat in &self.seats {
                seat.clear_focus();
            }
            return;
        };
        let layout = self.layout.get_or_insert_with(|| {
            let mut layout = Layout::new(bounds);
            layout.add_screen(DESK);
            layout
        });
        layout.resize_output(bounds);
        let count = self.windows.len();
        for (i, client) in self.windows.iter_mut().enumerate() {
            let rect = tile(bounds.width, bounds.height, i, count);
            if layout.window_rect(client.id).is_none() {
                layout.add_window(DESK, client.id, rect);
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
        if let Some(id) = self.requested.take() {
            layout.focus(id);
        }
        if layout.focused().is_none() {
            let top = layout.visible_windows(DESK).next_back().map(|w| w.id);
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
            for client in &self.windows {
                client.window.hide();
            }
            return;
        }
        let Some(layout) = &self.layout else {
            return;
        };
        for view in layout.visible_windows(DESK) {
            let Some(client) = self.windows.iter_mut().find(|w| w.id == view.id) else {
                continue;
            };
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
            client.window.show();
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
                s.seats.push(id);
                s.needs_layout = true;
            },
            Window { id } => {
                s.needs_layout = true;
                s.next_id += 1;
                let key = WindowId(s.next_id);
                s.requested = Some(key);
                s.windows.push(Client {
                    id: key,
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
                s.needs_layout = true;
                s.requested = s.windows.iter().find(|w| w.window == window).map(|w| w.id);
            },
            seat::Event::Removed => {
                s.seats.retain(|other| other != seat);
                seat.destroy();
            },
            _ => {},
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
            window::Event::Closed => {
                s.needs_layout = true;
                let client = s.windows.remove(i);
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
