//! Opt-in supervisor control for the shared-launcher desktop.
//!
//! `--desktop` keeps the connected River stream on stdin and receives one
//! complete `view FOCUS [HIDDEN ...]` per private Unix datagram on stderr.
//! IDs are positive decimal WM creation IDs. There are at most three hidden
//! IDs, all distinct from the focus and launcher (1). There is no reply.
//! The last valid pending view replaces the entire hidden set at manage_start.
//! Windows remain alive, retain their creation order and count in every trace.
//! New windows start visible and follow the ordinary automatic focus path.

use super::{Client, Layout, Manager, Session, WindowId};
use rustix::{
    event::{PollFd, PollFlags, poll},
    io::Errno,
};
use std::{
    io::{self, ErrorKind},
    net::Shutdown,
    os::{fd::AsFd, unix::net::UnixDatagram},
};
use wayland_client::{EventQueue, backend::WaylandError};

const LAUNCHER: WindowId = WindowId(1);
const MAX_HIDDEN: usize = 3;
// "view" followed by up to four spaces and four decimal u64 values.
const MAX_PACKET: usize = 4 + (1 + MAX_HIDDEN) * 21;

#[derive(Debug, PartialEq, Eq)]
struct View {
    focus: WindowId,
    hidden: Vec<WindowId>,
}

fn id(field: &str) -> Option<WindowId> {
    if field.is_empty() || field.len() > 20 || !field.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value = field.parse::<u64>().ok()?;
    (value != 0).then_some(WindowId(value))
}

impl View {
    fn parse(packet: &[u8]) -> Option<Self> {
        if packet.len() > MAX_PACKET {
            return None;
        }
        let mut fields = std::str::from_utf8(packet).ok()?.split(' ');
        if fields.next()? != "view" {
            return None;
        }
        let focus = id(fields.next()?)?;
        let mut hidden = Vec::new();
        for field in fields {
            if hidden.len() == MAX_HIDDEN {
                return None;
            }
            let window = id(field)?;
            if window == LAUNCHER || window == focus || hidden.contains(&window) {
                return None;
            }
            hidden.push(window);
        }
        Some(Self { focus, hidden })
    }
}

#[derive(Default)]
pub(super) struct State {
    // Both endpoints count valid, ordered datagrams, including views
    // superseded before manage_start. Only applied views produce a trace.
    received: u64,
    pending: Option<View>,
    hidden: Vec<WindowId>,
}

impl State {
    pub(super) fn hidden(&self, id: WindowId) -> bool {
        self.hidden.contains(&id)
    }

    pub(super) fn closed(&mut self, id: WindowId) {
        self.hidden.retain(|&other| other != id);
    }

    // Return true only on the transition to pending. An outstanding dirty
    // request already guarantees a manage sequence for subsequent views.
    fn receive(&mut self, socket: &UnixDatagram) -> io::Result<bool> {
        let was_pending = self.pending.is_some();
        // An extra byte distinguishes an oversized, truncated datagram from
        // a valid maximum-length command. Never parse a truncated prefix.
        let mut packet = [0; MAX_PACKET + 1];
        loop {
            match socket.recv(&mut packet) {
                Ok(size) => {
                    if let Some(view) = View::parse(&packet[..size]) {
                        self.received += 1;
                        self.pending = Some(view);
                    }
                },
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) => return Err(err),
            }
        }
        Ok(!was_pending && self.pending.is_some())
    }

    pub(super) fn apply(
        &mut self,
        windows: &[Client],
        layout: Option<&mut Layout>,
    ) -> Option<WindowId> {
        let mut view = self.pending.take()?;
        println!("view_applied count={}", self.received);
        let live = |id: WindowId| windows.binary_search_by_key(&id, |w| w.id).is_ok();
        view.hidden.retain(|&id| live(id));
        self.hidden = view.hidden;
        if let Some(layout) = layout {
            for &id in &self.hidden {
                // Removing the layout entry also clears its keyboard focus.
                // The River client itself stays alive for the next switch.
                layout.remove_window(id);
            }
        }
        Some(if live(view.focus) {
            view.focus
        } else {
            LAUNCHER
        })
    }
}

pub(super) fn control() -> io::Result<UnixDatagram> {
    let socket = UnixDatagram::from(io::stderr().as_fd().try_clone_to_owned()?);
    // The duplicate shares its socket with fd 2. Prevent diagnostics from
    // becoming datagrams on this receive-only supervisor channel.
    socket.shutdown(Shutdown::Write)?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

fn wait(fds: &mut [PollFd<'_>]) -> io::Result<()> {
    loop {
        match poll(fds, None) {
            Ok(_) => return Ok(()),
            Err(Errno::INTR) => continue,
            Err(err) => return Err(err.into()),
        }
    }
}

fn disconnected(events: PollFlags) -> bool {
    events.intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL | PollFlags::RDHUP)
}

fn would_block(err: &WaylandError) -> bool {
    matches!(err, WaylandError::Io(e) if e.kind() == ErrorKind::WouldBlock)
}

/// Drive the private control socket and Wayland on one thread. Always drain
/// queued callbacks before sleeping. A prepared read is either consumed on
/// input readiness or cancelled by dropping its guard. Only subscribe to
/// writable readiness while a flush is actually blocked.
pub(super) fn dispatch(
    queue: &mut EventQueue<Session>,
    session: &mut Session,
    wm: &Manager,
    control: UnixDatagram,
) -> Result<(), Box<dyn std::error::Error>> {
    loop {
        queue.dispatch_pending(session)?;
        let blocked = match queue.flush() {
            Ok(()) => false,
            Err(err) if would_block(&err) => true,
            Err(err) => return Err(err.into()),
        };
        if session.finished {
            if !blocked {
                return Ok(());
            }
            // Deliver the final destroy requests without scheduling another
            // manage cycle or spinning on a full Wayland send buffer.
            let mut fds = [PollFd::new(&*queue, PollFlags::OUT)];
            wait(&mut fds)?;
            if disconnected(fds[0].revents()) {
                return Err("River disconnected during final flush".into());
            }
            continue;
        }

        let Some(guard) = queue.prepare_read() else {
            // The backend already has events to dispatch.
            continue;
        };
        let mut interest = PollFlags::IN | PollFlags::RDHUP;
        if blocked {
            interest |= PollFlags::OUT;
        }
        let mut fds = [
            PollFd::new(&*queue, interest),
            PollFd::new(&control, PollFlags::IN | PollFlags::RDHUP),
        ];
        wait(&mut fds)?;
        let river = fds[0].revents();
        let commands = fds[1].revents();
        if river.contains(PollFlags::IN) {
            match guard.read() {
                Ok(_) => {},
                Err(err) if would_block(&err) && !disconnected(river) => {},
                Err(err) => return Err(err.into()),
            }
        } else {
            drop(guard);
            if disconnected(river) {
                return Err("River disconnected".into());
            }
        }
        if disconnected(commands) {
            return Err("desktop control disconnected".into());
        }
        // Stage commands before dispatching any simultaneously readable
        // manage_start. All protocol changes still happen in that callback.
        if commands.contains(PollFlags::IN)
            && session.desktop.receive(&control)?
            && !session.stopping
        {
            wm.manage_dirty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{DESK, Node, Output, Rect, Window};
    use std::os::unix::net::UnixStream;
    use wayland_client::{Connection, Proxy};

    #[test]
    fn strict_complete_views() {
        assert_eq!(
            View::parse(b"view 1"),
            Some(View {
                focus: LAUNCHER,
                hidden: Vec::new(),
            })
        );
        assert_eq!(
            View::parse(b"view 5 2 3 4"),
            Some(View {
                focus: WindowId(5),
                hidden: vec![WindowId(2), WindowId(3), WindowId(4)],
            })
        );
        for packet in [
            &b""[..],
            b"view",
            b"view ",
            b"view 0",
            b"view -1",
            b"view +1",
            b"view 18446744073709551616",
            b"view 2 0",
            b"view 2 1",
            b"view 2 2",
            b"view 2 3 3",
            b"view 2 3 4 5 6",
            b"view  2",
            b"view 2 ",
            b"view 2\n",
            b"view\t2",
            b"view 2\0",
            b"view 2 \xff",
            b"focus 2",
        ] {
            assert_eq!(View::parse(packet), None, "{packet:?}");
        }
    }

    #[test]
    fn datagrams_coalesce_and_reject_truncated_valid_prefixes() -> io::Result<()> {
        let (sender, receiver) = UnixDatagram::pair()?;
        receiver.set_nonblocking(true)?;
        let mut state = State::default();
        assert!(!state.receive(&receiver)?);
        let maximum = b"view 18446744073709551615 18446744073709551614 18446744073709551613 18446744073709551612";
        assert_eq!(maximum.len(), MAX_PACKET);
        assert!(View::parse(maximum).is_some());
        let mut oversized = maximum.to_vec();
        oversized.extend_from_slice(&[b'9'; 512]);
        sender.send(&oversized)?;
        sender.send(b"")?;
        assert!(!state.receive(&receiver)?);
        assert!(state.pending.is_none());

        sender.send(b"view 2 3")?;
        sender.send(b"view 3 2")?;
        sender.send(b"view 3 1")?;
        sender.send(&oversized)?;
        assert!(state.receive(&receiver)?);
        assert_eq!(state.pending, View::parse(b"view 3 2"));
        sender.send(b"view 1 2 3")?;
        assert!(!state.receive(&receiver)?);
        assert_eq!(state.pending, View::parse(b"view 1 2 3"));
        assert_eq!(state.received, 3);
        assert!(!state.receive(&receiver)?);
        Ok(())
    }

    // Inert proxies with a dropped backend let the real manage/render paths
    // run without a compositor, a registry round trip or a desktop socket.
    fn fixture(ids: &[u64]) -> Result<Session, Box<dyn std::error::Error>> {
        let (stream, _peer) = UnixStream::pair()?;
        let connection = Connection::from_socket(stream)?;
        let backend = connection.backend().downgrade();
        let mut session = Session {
            outputs: vec![(Output::inert(backend.clone()), Rect::new(0, 0, 1279, 720))],
            needs_layout: true,
            ..Session::default()
        };
        for &id in ids {
            session.windows.push(Client {
                id: WindowId(id),
                screen: DESK,
                shown: true,
                window: Window::inert(backend.clone()),
                node: Node::inert(backend.clone()),
                needs_capabilities: false,
                proposed: None,
                actual: Some((1279, 720)),
                mapped: false,
            });
        }
        drop(connection);
        Ok(session)
    }

    #[test]
    fn stale_and_closed_ids_do_not_survive_a_view() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = fixture(&[1, 2, 3])?;
        session.requested = Some(WindowId(2));
        session.manage();
        session.desktop.pending = View::parse(b"view 3 2 77");
        // The requested client closes between receipt and manage_start.
        session.windows.retain(|w| w.id != WindowId(3));
        if let Some(layout) = &mut session.layout {
            layout.remove_window(WindowId(3));
        }
        session.manage();
        let layout = session.layout.as_ref().ok_or("missing layout")?;
        assert_eq!(layout.focused(), Some(LAUNCHER));
        assert_eq!(layout.window_rect(WindowId(2)), None);
        assert_eq!(session.desktop.hidden, vec![WindowId(2)]);
        assert!(!session.desktop.hidden(WindowId(77)));
        assert!(session.desktop.pending.is_none());
        session.desktop.closed(WindowId(2));
        assert!(!session.desktop.hidden(WindowId(2)));
        Ok(())
    }

    #[test]
    fn switching_retiles_visible_clients_without_reordering_or_remapping()
    -> Result<(), Box<dyn std::error::Error>> {
        let ids = [1, 2, 3, 4, 5];
        let mut session = fixture(&ids)?;
        session.requested = Some(WindowId(2));
        session.manage();
        session.render();
        session.desktop.pending = View::parse(b"view 5 2 4");
        session.manage();
        let layout = session.layout.as_ref().ok_or("missing layout")?;
        assert_eq!(layout.focused(), Some(WindowId(5)));
        assert_eq!(layout.window_rect(WindowId(2)), None);
        assert_eq!(layout.window_rect(WindowId(4)), None);
        for (i, id) in [1, 3, 5].into_iter().enumerate() {
            assert_eq!(
                layout.window_rect(WindowId(id)),
                Some(super::super::tile(1279, 720, i, 3))
            );
        }
        // Visibility changes are deferred until render_start.
        assert!(session.windows.iter().all(|w| w.shown));
        session.render();
        assert_eq!(
            session.windows.iter().map(|w| w.id.0).collect::<Vec<_>>(),
            ids
        );
        assert!(session.windows.iter().all(|w| w.mapped));
        assert_eq!(
            session
                .windows
                .iter()
                .filter(|w| w.shown)
                .map(|w| w.id.0)
                .collect::<Vec<_>>(),
            vec![1, 3, 5]
        );

        session.desktop.pending = View::parse(b"view 2 3 5");
        session.manage();
        session.render();
        let layout = session.layout.as_ref().ok_or("missing layout")?;
        assert_eq!(layout.focused(), Some(WindowId(2)));
        assert_eq!(layout.window_rect(WindowId(5)), None);
        for (i, id) in [1, 2, 4].into_iter().enumerate() {
            assert_eq!(
                layout.window_rect(WindowId(id)),
                Some(super::super::tile(1279, 720, i, 3))
            );
        }
        assert_eq!(
            session
                .windows
                .iter()
                .filter(|w| w.shown)
                .map(|w| w.id.0)
                .collect::<Vec<_>>(),
            vec![1, 2, 4]
        );

        session.desktop.pending = View::parse(b"view 1");
        session.manage();
        session.render();
        assert!(session.windows.iter().all(|w| w.shown && w.mapped));
        assert_eq!(
            session.layout.as_ref().and_then(Layout::focused),
            Some(LAUNCHER)
        );
        Ok(())
    }

    #[test]
    fn new_windows_remain_visible_and_take_focus() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = fixture(&[1, 2])?;
        session.desktop.pending = View::parse(b"view 1 2 3");
        session.manage();
        session.render();
        // ID 3 was stale when the view was applied. A subsequent creation
        // must not inherit that hidden membership.
        let mut added = fixture(&[3])?;
        session.windows.append(&mut added.windows);
        session.requested = Some(WindowId(3));
        session.needs_layout = true;
        session.manage();
        session.render();
        let layout = session.layout.as_ref().ok_or("missing layout")?;
        assert_eq!(layout.focused(), Some(WindowId(3)));
        assert_eq!(layout.window_rect(WindowId(2)), None);
        assert_eq!(
            layout.window_rect(WindowId(3)),
            Some(super::super::tile(1279, 720, 1, 2))
        );
        assert!(session.windows[2].shown);
        assert!(!session.windows[1].shown);
        Ok(())
    }
}
