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
        .context("Open the chat first, then try again.")?;
    let tr = c.transcript.as_ref().context("Chat unavailable")?;
    ensure!(
        !tr.auto_accept && !moonframe_chat_view::never_asks(tr) && tr.auth.is_none(),
        "Set the chat to a mode that asks for permissions, then try again."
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
    // keep-sorted start
    End(Outcome, &'static str),
    Started(String),
    // keep-sorted end
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Outcome {
    // keep-sorted start
    Canceled,
    Completed,
    Failed,
    Unknown,
    // keep-sorted end
}

pub(super) enum Guard {
    // keep-sorted start
    AwaitingReview,
    Observing(Turn),
    // keep-sorted end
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

impl Guard {
    pub(super) fn new(cmd: CommandId, text: String, tx: Sender<Signal>, deadline: Instant) -> Self {
        Self::Observing(Turn {
            deadline,
            cmd,
            text,
            ack: false,
            entry: None,
            started: false,
            end: None,
            tx,
        })
    }
}

impl Turn {
    fn observe(&mut self, m: &ServerMessage) -> Option<Signal> {
        match m {
            ServerMessage::Ack { id, rejected } if *id == self.cmd => {
                if rejected.is_some() {
                    return Some(Signal::End(
                        Outcome::Failed,
                        "Agent refused the guarded command",
                    ));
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
                    return Some(Signal::End(Outcome::Unknown, "Another prompt intervened"));
                },
                EntryKind::Turn(t) if self.entry.is_some() => self.end = Some(t.end),
                _ => {},
            },
            _ => return None,
        }
        if !self.ack {
            return None;
        }
        let entry = self.entry.as_ref()?;
        if !self.started {
            self.started = true;
            let _ = self.tx.send(Signal::Started(entry.clone()));
        }
        Some(match self.end? {
            TurnEnd::Done => Signal::End(Outcome::Completed, ""),
            TurnEnd::Cancelled => Signal::End(Outcome::Canceled, "Turn canceled"),
            _ => Signal::End(Outcome::Failed, "Agent did not complete the turn"),
        })
    }
}

impl Runtime {
    pub(crate) fn begin_recovery(&mut self) {
        self.recovering = true;
    }

    pub(crate) fn recover(&mut self, handles: HashSet<String>) {
        self.recovered = handles;
        self.recovering = false;
    }

    // After the receipt deadline an idle conversation can be reconciled.
    // Keep suppressing automatic permissions for late activity until the
    // operator releases the hold or we see matching terminal evidence.
    fn active(&self, id: &str) -> bool {
        matches!(self.turns.get(id), Some(Guard::Observing(turn)) if Instant::now() < turn.deadline)
    }

    pub(super) fn reconciled(&mut self, id: &str) {
        if !self.active(id) {
            self.recovered.remove(id);
            self.turns.remove(id);
        }
    }

    pub(crate) fn suppresses_approvals(&self, id: &str) -> bool {
        self.recovering || self.recovered.contains(id) || self.turns.contains_key(id)
    }

    pub(crate) fn observe(&mut self, id: &str, m: &ServerMessage) {
        let Some(Guard::Observing(turn)) = self.turns.get_mut(id) else {
            return;
        };
        let Some(signal) = turn.observe(m) else {
            return;
        };
        if let Signal::End(Outcome::Unknown, reason) = signal {
            return self.hold(id, reason);
        }
        let _ = turn.tx.send(signal);
        self.turns.remove(id);
    }

    pub(crate) fn disconnect(&mut self, id: &str) {
        self.hold(id, "Lost the chat connection");
    }

    // Losing the observer ends receipt tracking, but the agent can still
    // be working. Snapshots and late events cannot lift this guard.
    fn hold(&mut self, id: &str, reason: &'static str) {
        let Some(guard) = self.turns.get_mut(id) else {
            return;
        };
        let Guard::Observing(turn) = guard else {
            return;
        };
        let _ = turn.tx.send(Signal::End(Outcome::Unknown, reason));
        *guard = Guard::AwaitingReview;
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
                by_hand: false,
                text: text.clone()
            },
            false
        ),
        "Chat writer unavailable"
    );
    s.scheduler
        .turns
        .insert(id.to_owned(), Guard::new(cmd, text, tx, deadline));
    Ok(rx)
}
