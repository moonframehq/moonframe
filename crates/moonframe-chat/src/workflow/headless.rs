//! One disposable sheprd-acp worker. Bound prompts and explicit turn evidence
//! follow the scheduler's rules. A transport failure never repeats work.
use {
    super::Spec,
    crate::{connection, link, program},
    anyhow::{Context, Result, bail, ensure},
    herdr_chat_protocol::{
        Change, ClientKind, ClientMessage, Command, CommandId, EndpointId, EntryKind,
        OptionCategory, ServerMessage, Settings, Status, Transcript, TurnEnd, VERSION,
        automation::chat_key, read_frame, write_frame,
    },
    std::{
        path::Path,
        sync::mpsc::{self, Receiver},
        thread,
        time::Instant,
    },
};

pub(super) struct Session {
    worker: Worker,
    writer: connection::Line,
    events: Receiver<ServerMessage>,
    deadline: Instant,
    transcript: Transcript,
    agent: String,
    model: String,
}

struct Worker(program::Started);

impl Drop for Worker {
    fn drop(&mut self) {
        if program::alive(&self.0.endpoint) {
            program::end(self.0.pid);
        }
    }
}

impl Session {
    pub fn open(spec: &Spec, cwd: &Path, deadline: Instant) -> Result<Self> {
        let home = moonframe_providers::program::home();
        let path = moonframe_providers::program::search_path(
            std::env::var_os("PATH").as_deref(),
            home.as_deref(),
        );
        let program = program::find(
            None,
            &program::shipped(std::env::current_exe().ok().as_deref()),
            &path,
            &program::bundled(home.as_deref()),
        )
        .program
        .context("Install sheprd-acp first")?;
        let settings = Settings {
            agent: spec.agent.clone(),
            model: (!spec.model.is_empty()).then(|| spec.model.clone()),
            ..Default::default()
        }
        .encode()?;
        let spawn = program::Spawn {
            program: &program,
            fixture: None,
            agent: &spec.agent,
            cwd,
            load: None,
            thread_id: None,
            settings: Some(&settings),
            asks: true,
            path: &path,
            log: None,
            mcp_servers: &[],
        };
        let worker = Worker(
            program::spawn(&spawn, |_| {}, || Instant::now() >= deadline)
                .map_err(anyhow::Error::msg)?,
        );
        let address =
            program::endpoint::address(&worker.0.endpoint).context("Missing worker address")?;
        let (mut reader, mut writer) = connection::connect(&address)?;
        write_frame(&mut writer, &ClientMessage::Hello {
            client: ClientKind::Cli,
            revision: 8,
            since: None,
            version: VERSION,
            auth: false,
            drafts: false,
            initial_tail: 0,
            lazy_media: false,
            reports: false,
            roles: false,
            viewed: false,
        })?;
        let (tx, events) = mpsc::sync_channel(8);
        thread::Builder::new()
            .name("workflow-reader".into())
            .spawn(move || {
                while let Ok(Some(event)) = read_frame(&mut reader) {
                    if tx.send(event).is_err() {
                        break;
                    }
                }
            })?;
        let mut session = Self {
            worker,
            writer,
            events,
            deadline,
            transcript: Transcript::new(&spec.agent),
            agent: spec.agent.clone(),
            model: spec.model.clone(),
        };
        while session.transcript.status != Status::Idle || session.transcript.session.is_none() {
            session.receive(true)?;
        }
        Ok(session)
    }

    fn receive(&mut self, opening: bool) -> Result<ServerMessage> {
        let wait = self
            .deadline
            .checked_duration_since(Instant::now())
            .context("Workflow timed out")?;
        let event = self
            .events
            .recv_timeout(wait)
            .context("Workflow timed out or disconnected")?;
        match &event {
            ServerMessage::Snapshot { transcript, .. } if opening => {
                self.transcript = (**transcript).clone()
            },
            ServerMessage::Change { change, .. } => self.transcript.apply(change)?,
            ServerMessage::Welcome { .. } | ServerMessage::Ack { .. } => {},
            _ => bail!("Unexpected change to workflow session"),
        }
        let tr = &self.transcript;
        ensure!(
            tr.permissions.is_empty() && tr.auth.is_none(),
            "Agent requires permission or sign-in. Run in Simple."
        );
        ensure!(
            tr.status.accepts_prompts() && !matches!(tr.status, Status::Exited { .. }),
            "Agent stopped or failed"
        );
        Ok(event)
    }

    pub fn ask(&mut self, text: &str) -> Result<String> {
        let endpoint = &self.worker.0.endpoint;
        let command = bound(endpoint, &self.transcript, &self.agent, &self.model, text)?;
        let id = CommandId::random();
        ensure!(Instant::now() < self.deadline, "Workflow timed out");
        ensure!(
            link::command(&mut self.writer, id, command, false),
            "Could not send workflow"
        );
        let mut ack = false;
        let mut seen = false;
        let mut done = false;
        loop {
            let event = self.receive(false)?;
            match event {
                ServerMessage::Ack {
                    id: reply,
                    rejected,
                } if reply == id => {
                    ensure!(rejected.is_none(), "Agent rejected the workflow");
                    ack = true;
                },
                ServerMessage::Change {
                    change: Change::Push { entry },
                    ..
                } => match entry.kind {
                    EntryKind::User { text: sent, .. } => {
                        ensure!(!seen && sent == text, "Another prompt intervened");
                        seen = true;
                    },
                    EntryKind::Turn(turn) => {
                        ensure!(
                            seen && turn.end == TurnEnd::Done,
                            "Workflow turn did not complete"
                        );
                        done = true;
                    },
                    _ => {},
                },
                _ => {},
            }
            if ack && done && self.transcript.status == Status::Idle {
                return Ok(last_answer(&self.transcript));
            }
        }
    }
}

fn bound(
    endpoint: &EndpointId,
    tr: &Transcript,
    agent: &str,
    model: &str,
    text: &str,
) -> Result<Command> {
    ensure!(
        tr.status == Status::Idle
            && tr.permissions.is_empty()
            && tr.auth.is_none()
            && !tr.auto_accept
            && !moonframe_chat_view::never_asks(tr),
        "Use an idle agent that asks for permissions"
    );
    let same = if agent == program::goose::ID {
        tr.agent.eq_ignore_ascii_case(program::goose::ID)
    } else {
        let expected = agent.parse::<herdr_chat_protocol::Agent>()?;
        [
            expected.name(),
            expected.wire_name(),
            expected.display_name(),
        ]
        .iter()
        .any(|id| tr.agent.eq_ignore_ascii_case(id))
    };
    ensure!(
        same && (model.is_empty() || tr.current_choice(OptionCategory::Model) == Some(model)),
        "Agent or model differs from the workflow preference"
    );
    Ok(Command::BoundPrompt {
        endpoint: endpoint.clone(),
        key: chat_key(endpoint, tr).context("Missing writable session")?,
        idle_only: true,
        by_hand: false,
        text: text.to_owned(),
    })
}

fn last_answer(tr: &Transcript) -> String {
    for entry in tr.entries.iter().rev() {
        match &entry.kind {
            EntryKind::Agent { text } => return text.clone(),
            EntryKind::User { .. } => break,
            _ => {},
        }
    }
    String::new()
}
