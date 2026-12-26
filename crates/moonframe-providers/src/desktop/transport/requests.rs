//! What a mod's window asks of the player's transport: to mount, unmount,
//! show or hide, and control a view of it. Never blocks the UI thread.

use {
    super::{
        super::{Reply, SendReply},
        ActiveMount, LiveTransport, all_commands, error_reply,
    },
    moonframe_core::{DesktopRequest, Workspace},
    moonframe_desktop::{
        ComponentExport, Error, MountBinding, MountedComponent, PLAYER_TRANSPORT_ID,
        PLAYER_TRANSPORT_VERSION, TransportCommand, TransportSnapshot, TransportState,
    },
    std::sync::mpsc::TrySendError,
};

/// One mod's window, as it was when it asked: a reloaded mod is another.
#[derive(Clone, Copy)]
struct Viewer<'a> {
    owner: &'a str,
    generation: u64,
}

impl Viewer<'_> {
    fn has(self, active: &ActiveMount) -> bool {
        active.owner == self.owner && active.generation == self.generation
    }

    fn is_for(self, reply: &Reply) -> bool {
        reply.owner == self.owner && reply.generation == self.generation
    }

    fn refusal(self, op: &str, mount: Option<&str>, code: Error) -> Reply {
        error_reply(self.owner, self.generation, op, mount, code)
    }
}

impl LiveTransport {
    /// Handle Mount, Unmount, Visibility or Control requests from a window.
    /// Never blocks the UI thread.
    pub(in crate::desktop) fn handle_request(
        &self,
        ws: &Workspace,
        from: &str,
        request: DesktopRequest,
        send: SendReply,
    ) {
        let current = |generation| ws.desktop_generation(from) == Some(generation);
        let asker = |generation| Viewer {
            owner: from,
            generation,
        };
        match request {
            DesktopRequest::Mount {
                component,
                op,
                target,
                read_only,
                generation,
            } if current(generation) => {
                let from = asker(generation);
                let target = target.as_deref().unwrap_or(from.owner);
                let viewer = match self.authorize(ws, from, &component, &op, target) {
                    Ok(viewer) => viewer,
                    Err(code) => return send(from.refusal(&op, None, code)),
                };
                match self.mount(viewer, read_only, &send) {
                    Ok(Some(reply)) => send(reply),
                    Ok(None) => {},
                    Err(code) => send(viewer.refusal(&op, None, code)),
                }
            },
            DesktopRequest::Unmount { mount, generation } if current(generation) => {
                self.unmount(asker(generation), &mount);
            },
            DesktopRequest::Visibility {
                mount,
                visible,
                generation,
            } if current(generation) => {
                if let Some((send, reply)) =
                    self.set_visible(asker(generation), &mount, visible, send)
                {
                    send(reply);
                }
            },
            DesktopRequest::Control {
                mount,
                command,
                frame,
                generation,
            } if current(generation) => {
                let from = asker(generation);
                if let Err(code) = self.control(from, &mount, &command, frame) {
                    send(from.refusal(&self.op, Some(&mount), code));
                }
            },
            // The window that asked has reloaded since.
            DesktopRequest::Mount { .. }
            | DesktopRequest::Unmount { .. }
            | DesktopRequest::Visibility { .. }
            | DesktopRequest::Control { .. } => {},
            DesktopRequest::Choose { .. } | DesktopRequest::Cancel { .. } => {},
        }
    }

    /// Whether `from` may mount `component` in `target`'s window, which it
    /// answers as it is now.
    fn authorize<'a>(
        &self,
        ws: &Workspace,
        from: Viewer<'_>,
        component: &str,
        op: &str,
        target: &'a str,
    ) -> Result<Viewer<'a>, Error> {
        if component != PLAYER_TRANSPORT_ID {
            return Err(Error::Unsupported);
        }
        if op != self.op {
            return Err(Error::Stale);
        }
        // Only the initiating generation can delegate controls. A viewer
        // may know the operation alias but cannot grant itself more access.
        let authorized = from.owner == self.owner
            && from.generation == self.owner_generation
            && (target == from.owner || target == "transport");
        if !authorized {
            return Err(Error::Denied);
        }
        let generation = ws.desktop_generation(target).ok_or(Error::Unavailable)?;
        Ok(Viewer {
            owner: target,
            generation,
        })
    }

    /// Mount a view for `viewer`, or keep the one it has. The reply is what to
    /// tell it, when there is something new.
    fn mount(
        &self,
        viewer: Viewer<'_>,
        read_only: bool,
        send: &SendReply,
    ) -> Result<Option<Reply>, Error> {
        let mut guard = self.inner();
        if guard.closed {
            return Err(Error::Unavailable);
        }
        // Reuse an existing mount for the same viewer generation and
        // access level so focusing an open controls window never resets
        // hidden visibility or wakes a hidden view.
        if let Some((mount_id, active)) = guard
            .mounts
            .iter_mut()
            .find(|(_, active)| viewer.has(active))
            && active.mounted.allowed_commands().is_empty() == read_only
        {
            active.send = send.clone();
            if !active.mounted.is_visible() {
                return Ok(None);
            }
            let snapshot = self.snapshot_of(&active.mounted);
            return Ok(active.reply_if_new(mount_id, &self.op, &snapshot));
        }
        // Preserve hidden visibility if replacing a mount for the same
        // viewer generation (e.g. changing read_only or re-granting).
        let was_hidden = guard
            .mounts
            .values()
            .any(|active| viewer.has(active) && !active.mounted.is_visible())
            || guard.deferred.values().any(|reply| viewer.is_for(reply));
        // Replace any prior mount owned by the same viewer on remount.
        guard
            .mounts
            .retain(|_, active| active.owner != viewer.owner);
        guard
            .deferred
            .retain(|_, reply| reply.owner != viewer.owner);
        let export = guard.export.as_ref().ok_or(Error::Unavailable)?;
        let binding = if read_only {
            MountBinding::read_only(viewer.owner)
        } else {
            MountBinding::controlled(viewer.owner, all_commands())
        }
        .map_err(|_| Error::Invalid)?;
        let mounted = guard.registry.mount(export, binding)?;
        if was_hidden {
            mounted.set_visible(false);
        }
        let snapshot = self.snapshot_of(&mounted);
        let mount_id = mounted.id().as_str().to_owned();
        let active = ActiveMount {
            owner: viewer.owner.to_owned(),
            generation: viewer.generation,
            mounted,
            send: send.clone(),
            last_sent_seq: snapshot.seq,
        };
        let reply = active.reply(&mount_id, &self.op, &snapshot);
        guard.mounts.insert(mount_id, active);
        Ok(Some(reply))
    }

    fn snapshot_of(&self, mounted: &MountedComponent) -> TransportSnapshot {
        mounted.snapshot().unwrap_or_else(|code| {
            TransportSnapshot::unavailable(self.real_op, PLAYER_TRANSPORT_VERSION, code)
        })
    }

    fn unmount(&self, from: Viewer<'_>, mount: &str) {
        let mut guard = self.inner();
        if guard.deferred.get(mount).is_some_and(|r| from.is_for(r)) {
            guard.deferred.remove(mount);
        }
        if guard.mounts.get(mount).is_some_and(|m| from.has(m)) {
            guard.mounts.remove(mount);
        }
    }

    /// Show or hide a view. One shown again may have missed something: the
    /// reply, and where to send it.
    fn set_visible(
        &self,
        from: Viewer<'_>,
        mount: &str,
        visible: bool,
        send: SendReply,
    ) -> Option<(SendReply, Reply)> {
        let mut guard = self.inner();
        if visible
            && guard.deferred.get(mount).is_some_and(|r| from.is_for(r))
            && let Some(reply) = guard.deferred.remove(mount)
        {
            return Some((send, reply));
        }
        let snapshot = guard.export.as_ref().map(ComponentExport::snapshot);
        let active = guard.mounts.get_mut(mount).filter(|m| from.has(m))?;
        active.mounted.set_visible(visible);
        if !visible {
            return None;
        }
        let reply = active.reply_if_new(mount, &self.op, &snapshot?)?;
        Some((active.send.clone(), reply))
    }

    /// Queue `command` for the backend's worker, if this view may give it.
    fn control(
        &self,
        from: Viewer<'_>,
        mount: &str,
        command: &str,
        frame: Option<u64>,
    ) -> Result<(), Error> {
        let command = match (command, frame) {
            ("pause", None) => TransportCommand::Pause,
            ("resume", None) => TransportCommand::Resume,
            ("seek", Some(frame)) => TransportCommand::Seek { frame },
            ("stop", None) => TransportCommand::Stop,
            _ => return Err(Error::Invalid),
        };
        let guard = self.inner();
        let active = guard
            .mounts
            .get(mount)
            .filter(|m| from.has(m))
            .ok_or(Error::Unavailable)?;
        if !active.mounted.is_compatible() {
            return Err(Error::Unsupported);
        }
        if !active.mounted.allowed_commands().contains(&command.kind()) {
            return Err(Error::Denied);
        }
        let running = guard.export.as_ref().is_some_and(|export| {
            let state = export.snapshot().state;
            !state.is_terminal() && state != TransportState::Unknown
        });
        if guard.closed || !running {
            return Err(Error::Unavailable);
        }
        let queue = guard.cmd_tx.clone().ok_or(Error::Unavailable)?;
        drop(guard);
        queue
            .try_send((mount.to_owned(), command))
            .map_err(|error| match error {
                TrySendError::Full(_) => Error::Busy,
                TrySendError::Disconnected(_) => Error::Unavailable,
            })
    }
}
