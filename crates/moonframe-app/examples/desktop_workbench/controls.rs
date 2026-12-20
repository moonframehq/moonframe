//! One optional view of the current child. Only the shell can mount it.
//! Shared by the child reader and provider workers. Never do I/O under this lock.
use {
    moonframe_core::Data,
    moonframe_desktop::{
        ComponentSpec, Error, LocalComponent, LocalValue, MountBinding, MountId, TransportCommand,
        TransportCommandKind, transport::TransportStatus,
    },
    moonframe_providers::{Handle, Origin},
};

pub(super) const VIEW: &str = "controls";

#[derive(Default)]
pub(super) struct Controls {
    latest: Option<(String, TransportStatus)>,
    mounted: Option<Mounted>,
    last_ticket: i64,
    pending_seeks: u64,
    seek_epoch: i64,
}

struct Mounted {
    component: LocalComponent<TransportCommand>,
    id: MountId,
    ticket: i64,
    generation: i64,
    origin: Origin,
    revision: u64,
    // All delivered revisions in this interval describe the same controls.
    // Only advancing playhead ticks may extend the interval.
    first_valid_revision: u64,
    delivered: u64,
    visible: bool,
}

pub(super) struct Delivery(Origin, Data);

impl Delivery {
    pub fn send(self, ui: &Handle) {
        ui.send_to_origin(self.0, VIEW, self.1);
    }
}

fn projection(op: &str, status: TransportStatus, revision: u64) -> Vec<LocalValue> {
    use LocalValue::{Text, Unsigned};
    vec![
        Text(
            if status.playing {
                "playing"
            } else {
                "paused"
            }
            .into(),
        ),
        Unsigned(status.position),
        Unsigned(status.total),
        Unsigned(status.sample_rate.into()),
        Text(op.into()),
        Unsigned(revision),
    ]
}

fn policy(visible: bool) -> Result<MountBinding, Error> {
    use TransportCommandKind::{Pause, Resume, Seek};
    Ok(MountBinding::controlled(VIEW, [Pause, Resume, Seek])?.with_visible(visible))
}

impl Mounted {
    fn publish(
        &mut self,
        op: &str,
        status: TransportStatus,
        position_only: bool,
    ) -> Option<Delivery> {
        if !self.visible {
            return None;
        }
        self.revision += 1;
        self.component
            .publish(projection(op, status, self.revision))
            .ok()?;
        self.deliver(position_only)
    }

    fn drain(&mut self) -> Option<Delivery> {
        self.deliver(false)
    }

    fn deliver(&mut self, position_only: bool) -> Option<Delivery> {
        let update = self.component.take_update(&self.id).ok()??;
        if !position_only || self.delivered.checked_add(1) != Some(update.seq) {
            self.first_valid_revision = update.seq;
        }
        self.delivered = update.seq;
        let fields = update.fields.iter();
        let mut data = fields
            .zip(update.values)
            .map(|(key, value)| {
                let value = match value {
                    LocalValue::Bool(b) => Data::Bool(*b),
                    LocalValue::Text(s) => Data::from(s.clone()),
                    LocalValue::Unsigned(n) => Data::Integer(*n as i64),
                };
                (key.as_str(), value)
            })
            .collect::<Vec<_>>();
        data.extend([
            ("mount", self.id.as_str().into()),
            ("version", i64::from(update.version).into()),
            ("ticket", self.ticket.into()),
            ("generation", self.generation.into()),
            ("revision", update.seq.to_string().into()),
        ]);
        Some(Delivery(self.origin, Data::map(data)))
    }
}

fn word<'a>(msg: &'a Data, key: &str) -> Result<&'a str, Error> {
    msg.get(key).and_then(Data::as_str).ok_or(Error::Invalid)
}

fn number(msg: &Data, key: &str) -> Result<i64, Error> {
    msg.get(key).and_then(Data::as_i64).ok_or(Error::Invalid)
}

impl Controls {
    pub fn seek_epoch(&self) -> i64 {
        self.seek_epoch
    }

    pub fn progress(
        &mut self,
        op: &str,
        status: TransportStatus,
        seek_ack: bool,
    ) -> Option<Delivery> {
        let mut position_only = false;
        if let Some((last, previous)) = &mut self.latest {
            if last != op {
                self.mounted = None;
                *last = op.into();
                self.pending_seeks = 0;
                self.seek_epoch = 0;
            } else if seek_ack {
                // The socket reader is the sole source of acknowledgements.
                // Even an unchanged position closes the old click interval.
                self.pending_seeks = self.pending_seeks.saturating_sub(1);
                self.seek_epoch += 1;
            } else if *previous == status {
                return None;
            }
            position_only = !seek_ack
                && previous.playing
                && status.playing
                && status.position > previous.position
                && status.total == previous.total
                && status.sample_rate == previous.sample_rate;
            *previous = status;
        } else {
            self.latest = Some((op.into(), status));
        }
        if self.pending_seeks != 0 {
            return None;
        }
        self.mounted.as_mut()?.publish(op, status, position_only)
    }

    // The provider serializes writes. Reserve before releasing the lock so
    // even an immediate reply cannot overtake admission. Absolute slider
    // targets may queue, but a relative step needs a settled playhead.
    pub fn owner_seek(&mut self, op: &str, basis: Option<i64>) -> Result<(), Error> {
        if self
            .latest
            .as_ref()
            .is_none_or(|(current, _)| current != op)
            || basis.is_some_and(|epoch| epoch != self.seek_epoch || self.pending_seeks != 0)
        {
            return Err(Error::Stale);
        }
        self.pending_seeks = self
            .pending_seeks
            .checked_add(1)
            .ok_or(Error::Unavailable)?;
        Ok(())
    }

    // A failed write has no reply. Earlier complete writes still need theirs.
    pub fn seek_write_failed(&mut self, op: &str) -> Option<Delivery> {
        let (current, status) = self.latest.as_ref()?;
        if current != op {
            return None;
        }
        self.pending_seeks = self.pending_seeks.checked_sub(1)?;
        if self.pending_seeks != 0 {
            return None;
        }
        self.mounted.as_mut()?.publish(op, *status, false)
    }

    pub fn owner_command(&mut self, action: &str) -> Option<Delivery> {
        // Only the socket reader can publish a completed seek.
        if matches!(action, "seek" | "step") {
            return None;
        }
        if action == "stop" {
            self.mounted = None;
            return None;
        }
        if self.pending_seeks != 0 {
            return None;
        }
        let (op, status) = self.latest.as_ref()?;
        self.mounted.as_mut()?.publish(op, *status, false)
    }

    pub fn shell(&mut self, origin: Origin, msg: &Data) -> Result<Option<Delivery>, Error> {
        // A close after completion is an idempotent release.
        if word(msg, "action")? == "unmount" && self.mounted.is_none() {
            return Ok(None);
        }
        let (op, status) = self.latest.as_ref().ok_or(Error::Stale)?;
        if word(msg, "op")? != op {
            return Err(Error::Stale);
        }
        let ticket = number(msg, "ticket")?;
        if word(msg, "action")? == "unmount" {
            if self
                .mounted
                .as_ref()
                .is_some_and(|v| v.ticket == ticket && v.origin == origin)
            {
                self.mounted = None;
            }
            return Ok(None);
        }
        if number(msg, "version")? != 1 {
            return Err(Error::Unsupported);
        }
        if ticket <= self.last_ticket {
            return Err(Error::Stale);
        }
        let mut component = LocalComponent::new(
            ComponentSpec::player_transport(),
            projection(op, *status, 1),
        )?;
        let id = component.mount(policy(true)?)?;
        self.last_ticket = ticket;
        let view = self.mounted.insert(Mounted {
            component,
            id,
            ticket,
            generation: 0,
            origin,
            revision: 1,
            first_valid_revision: 0,
            delivered: 0,
            visible: true,
        });
        Ok(view.drain())
    }

    pub fn request(
        &mut self,
        origin: Origin,
        sender: &str,
        msg: &Data,
    ) -> Result<(Option<TransportCommand>, Option<Delivery>), Error> {
        let view = self.mounted.as_mut().ok_or(Error::Stale)?;
        if sender != VIEW || origin != view.origin {
            return Err(Error::Denied);
        }
        let (op, status) = self.latest.as_ref().ok_or(Error::Stale)?;
        if word(msg, "op")? != op {
            return Err(Error::Stale);
        }
        if number(msg, "version")? != 1 {
            return Err(Error::Unsupported);
        }
        let action = word(msg, "action")?;
        if action == "reconnect" {
            let generation = number(msg, "generation")?;
            if number(msg, "ticket")? != view.ticket || generation != view.generation + 1 {
                return Err(Error::Stale);
            }
            // Rotate only an existing, shell-approved grant. Dropping the old
            // id fences commands queued by the previous VM, even while paused.
            view.component.revoke(&view.id);
            view.id = view.component.mount(policy(view.visible)?)?;
            view.generation = generation;
            if view.visible {
                return Ok((None, view.drain()));
            }
            // Hidden controls need only the new id to request Show. No
            // playhead projection until the viewer becomes visible again.
            return Ok((
                None,
                Some(Delivery(
                    origin,
                    Data::map([
                        ("mount", view.id.as_str().into()),
                        ("op", op.as_str().into()),
                        ("version", 1_i64.into()),
                        ("ticket", view.ticket.into()),
                        ("generation", generation.into()),
                        ("revision", "0".into()),
                    ]),
                )),
            ));
        }
        if word(msg, "mount")? != view.id.as_str() {
            return Err(Error::Stale);
        }
        if action == "visibility" {
            let Some(Data::Bool(visible)) = msg.get("visible") else {
                return Err(Error::Invalid);
            };
            if view.visible == *visible {
                return Ok((None, None));
            }
            view.component.set_visible(&view.id, *visible)?;
            view.visible = *visible;
            // Show always starts a new interval, even if playback is paused.
            return Ok((None, view.publish(op, *status, false)));
        }
        if self.pending_seeks != 0 {
            return Err(Error::Stale);
        }
        let cmd = match (action, msg.get("frame")) {
            ("pause", None) => TransportCommand::Pause,
            ("resume", None) => TransportCommand::Resume,
            ("seek", Some(Data::Integer(frame)))
                if *frame >= 0 && *frame as u64 <= status.total =>
            {
                TransportCommand::Seek {
                    frame: *frame as u64,
                }
            },
            _ => return Err(Error::Denied),
        };
        let seq = word(msg, "revision")?.parse().map_err(|_| Error::Invalid)?;
        if !(view.first_valid_revision..=view.delivered).contains(&seq) {
            return Err(Error::Stale);
        }
        // Validate the displayed frame above, then dispatch against the exact
        // current sequence under the same lock. Admission consumes the entire
        // interval before any backend I/O.
        let admitted = view
            .component
            .dispatch(&view.id, sender, 1, view.delivered, cmd, Ok)?;
        if matches!(admitted, TransportCommand::Seek { .. }) {
            self.pending_seeks = 1;
            // The next publication must describe the result, never the
            // position we just asked the child to leave.
            return Ok((Some(admitted), None));
        }
        Ok((Some(admitted), view.drain()))
    }
}

#[cfg(test)]
mod tests;
