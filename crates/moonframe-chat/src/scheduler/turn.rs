//! Observe the same sequenced transcript as the chat view. Neither an ACK,
//! an idle transition nor an unrelated turn is evidence of completion.
use {
    super::*,
    crate::{Phase, State, link},
    herdr_chat_protocol::{
        Change, Command, CommandId, EndpointId, EntryKind, OptionCategory, OptionKind,
        ServerMessage, Status, TurnEnd, automation::chat_key,
    },
    std::{sync::mpsc::Receiver, time::Instant},
};

pub(super) fn busy(s: &State, id: &str) -> bool {
    let Some(c) = s.chat(id) else {
        return false;
    };
    if c.closing || s.detached {
        return false;
    }
    match c.phase {
        Phase::Starting | Phase::Reconnecting => true,
        Phase::Live => {
            s.scheduler.active(id)
                || s.autos.occupied(id)
                || s.versions.waits(c)
                || !c.held.is_empty()
                || s.pending.values().any(|p| p.chat == id)
                || c.transcript.as_ref().is_some_and(|t| {
                    matches!(t.status, Status::Starting | Status::Working)
                        || t.turn.is_some()
                        || !t.queued.is_empty()
                        || !t.permissions.is_empty()
                        || t.draft.as_ref().is_some_and(|d| !d.text.is_empty())
                })
        },
        _ => false,
    }
}

// A fresh endpoint after resuming is allowed only if the entire approved
// fingerprint, computed with the original endpoint, still matches.
pub(super) fn identity(s: &State, id: &str, pin: Option<&V>) -> Result<V> {
    let c = s
        .chat(id)
        .filter(|c| {
            c.owner == "shell"
                && !c.closing
                && !s.detached
                && c.phase == Phase::Live
                && !s.is_warm(id)
        })
        .context("Open the original conversation and refresh.")?;
    let tr = c.transcript.as_ref().context("Chat unavailable")?;
    ensure!(
        !tr.auto_accept && !moonframe_chat_view::never_asks(tr) && tr.auth.is_none(),
        "Use a mode that asks for permissions, then refresh."
    );
    let endpoint: EndpointId = match pin {
        Some(p) => serde_json::from_value(p["endpoint"].clone())?,
        None => c.endpoint.clone().context("Chat not attached")?,
    };
    let key = chat_key(&endpoint, tr).context("No writable session")?;
    let selected = |cat| {
        tr.option(cat)
            .map(|o| match &o.kind {
                OptionKind::Select { current, .. } => current.clone(),
                OptionKind::Toggle { current } => current.to_string(),
            })
            .unwrap_or_default()
    };
    let mode = tr
        .modes
        .as_ref()
        .map(|m| m.current.clone())
        .unwrap_or_else(|| selected(OptionCategory::Mode));
    let value = json!({"kind":"wake_conversation","chat":id,"endpoint":endpoint,"key":key,
        "session":tr.session.as_ref().context("No session")?.id,"cwd":c.cwd,
        "agent":c.agent,"mode":mode,"model":selected(OptionCategory::Model)});
    if let Some(pin) = pin {
        ensure!(
            pin == &value,
            "Conversation, agent, model or permissions changed"
        )
    }
    Ok(value)
}

pub(super) enum Signal {
    Started(String),
    End(&'static str, &'static str),
}

pub(super) struct Turn {
    deadline: Instant,
    cmd: CommandId,
    text: String,
    ack: bool,
    entry: Option<String>,
    started: bool,
    end: Option<TurnEnd>,
    tx: Sender<Signal>,
}

impl Turn {
    pub(super) fn new(cmd: CommandId, text: String, tx: Sender<Signal>, deadline: Instant) -> Self {
        Self {
            deadline,
            cmd,
            text,
            ack: false,
            entry: None,
            started: false,
            end: None,
            tx,
        }
    }

    fn observe(&mut self, m: &ServerMessage) -> Option<Signal> {
        match m {
            ServerMessage::Ack { id, rejected } if *id == self.cmd => {
                if rejected.is_some() {
                    return Some(Signal::End("failed", "Agent refused the guarded command"));
                }
                self.ack = true;
            },
            ServerMessage::Change {
                change: Change::Push { entry },
                ..
            } => match &entry.kind {
                EntryKind::User { text, .. } if self.entry.is_none() && text == &self.text => {
                    self.entry = Some(format!("{}_{}", self.cmd.0, entry.id.0));
                },
                EntryKind::User { .. } => {
                    return Some(Signal::End("unknown", "Another prompt intervened"));
                },
                EntryKind::Turn(t) if self.entry.is_some() => self.end = Some(t.end),
                _ => {},
            },
            _ => return None,
        }
        if self.ack
            && let Some(entry) = &self.entry
        {
            if !self.started {
                self.started = true;
                let _ = self.tx.send(Signal::Started(entry.clone()));
            }
            if let Some(end) = self.end {
                return Some(match end {
                    TurnEnd::Done => Signal::End("completed", ""),
                    TurnEnd::Cancelled => Signal::End("canceled", "Turn canceled"),
                    _ => Signal::End("failed", "Agent did not complete the turn"),
                });
            }
        }
        None
    }
}

impl Runtime {
    // After the receipt deadline an idle conversation can be reconciled.
    // Keep suppressing automatic permissions for late activity until the
    // operator releases the hold or we see matching terminal evidence.
    fn active(&self, id: &str) -> bool {
        self.turns
            .get(id)
            .is_some_and(|turn| Instant::now() < turn.deadline)
    }

    pub(super) fn reconciled(&mut self, id: &str) {
        if !self.active(id) {
            self.turns.remove(id);
        }
    }

    pub(crate) fn running(&self, id: &str) -> bool {
        self.turns.contains_key(id)
    }

    pub(crate) fn observe(&mut self, id: &str, m: &ServerMessage) {
        if let Some(turn) = self.turns.get_mut(id)
            && let Some(signal) = turn.observe(m)
        {
            let _ = turn.tx.send(signal);
            self.turns.remove(id);
        }
    }

    pub(crate) fn disconnect(&mut self, id: &str) {
        if let Some(turn) = self.turns.remove(id) {
            let _ = turn
                .tx
                .send(Signal::End("unknown", "Lost the chat connection"));
        }
    }
}

pub(super) fn dispatch(
    s: &mut State,
    id: &str,
    pin: &V,
    text: String,
    deadline: Instant,
) -> Result<Receiver<Signal>> {
    identity(s, id, Some(pin))?;
    ensure!(!busy(s, id), "Conversation became busy");
    let c = s.chat_mut(id).context("Missing chat")?;
    let tr = c.transcript.as_ref().context("Missing transcript")?;
    ensure!(tr.status == Status::Idle, "Chat is not idle");
    let endpoint = c.endpoint.clone().context("Missing endpoint")?;
    let key = chat_key(&endpoint, tr).context("Missing chat identity")?;
    let cmd = CommandId::random();
    let (tx, rx) = mpsc::channel();
    let writer = c.writer.as_mut().context("Chat disconnected")?;
    ensure!(
        link::command(
            writer,
            cmd,
            Command::BoundPrompt {
                endpoint,
                key,
                idle_only: true,
                text: text.clone()
            },
            false
        ),
        "Chat writer unavailable"
    );
    s.scheduler
        .turns
        .insert(id.to_owned(), Turn::new(cmd, text, tx, deadline));
    Ok(rx)
}
