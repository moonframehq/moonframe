//! Read-only links to a running Simple chat. A link owns its relay task.
//! Dropping it stops setup or serving without waiting on the UI thread.

mod text;

use {
    herdr_chat_protocol::{Cursor, EndpointId, Entry, EntryId, EntryKind, SessionInfo, Transcript},
    moonframe_chat_view::{auto, scheduled},
    secrecy::ExposeSecret,
    sheprd_relay::{Endpoint, client, endpoint::decode_pin},
    sheprd_share::{
        Content, History, MAX_LIFETIME,
        gateway::{Publish, Route},
        link,
        worker::{Owner, Snapshot},
    },
    std::{sync::Arc, thread},
    tokio::{
        runtime::Builder,
        sync::{mpsc, oneshot, watch},
    },
};

/// A relay chosen by the host, never by the chat or its agent.
pub struct Relay {
    endpoint: Endpoint,
    pin: [u8; 32],
}

impl Relay {
    /// Sheprd's built-in endpoints and QUIC pins from its signed relays.json
    /// at the workspace revision. Never learn a replacement pin from /v1/info.
    pub fn public() -> Vec<Self> {
        [
            (
                "https://sfo3.relay.sheprd.org",
                "CwavFJ088phCb422oqSczCoLrBYTe4rOm1L5pvaSmj4",
            ),
            (
                "https://ams3.relay.sheprd.org",
                "EPheL3TQ_cfMtzIEHjaV1lPx2Ynm-ygKbPRJcyfoj5U",
            ),
        ]
        .into_iter()
        .filter_map(|(address, pin)| Self::pinned(address, pin))
        .collect()
    }

    pub fn pinned(address: &str, pin: &str) -> Option<Self> {
        let endpoint = Endpoint::parse(address).ok()?;
        if !endpoint.is_secure() {
            return None;
        }
        Some(Self {
            endpoint,
            pin: decode_pin(pin)?,
        })
    }
}

/// The invitation stays in native memory until the user copies it.
pub enum Event<'a> {
    Ready { link: &'a str, expires_ms: u64 },
    Ended(Result<(), Error>),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The chat program did not confirm the sharing notice")]
    Unconfirmed,
    #[error("No sharing relay is available")]
    Unavailable,
    #[error("The chat is no longer connected")]
    Disconnected,
    #[error("Could not start the sharing worker")]
    Io(#[from] std::io::Error),
    #[error("Could not connect to the sharing relay")]
    Relay(#[from] client::Error),
    #[error("The sharing session could not continue")]
    Share(#[from] sheprd_share::Error),
}

/// Bind the owner's choice before the worker starts. A chat id can survive
/// a change of agent or a new connection.
pub struct Source {
    endpoint: EndpointId,
    cursor: Cursor,
    session: String,
    after: Option<EntryId>,
    private_turn: bool,
}

impl Source {
    /// A fully truncated transcript has lost its history boundary.
    pub fn session(chat: &Transcript) -> Option<&str> {
        let id = chat.session.as_ref()?.id.as_str();
        (!id.is_empty() && (!chat.truncated || !chat.entries.is_empty())).then_some(id)
    }

    pub fn capture(endpoint: &EndpointId, cursor: Cursor, chat: &Transcript) -> Option<Self> {
        let session = Self::session(chat)?;
        // Starting mid-delivery must not expose the agent's reply either. A
        // cut window with no boundary may have dropped the delivery prompt.
        let private_turn = chat
            .entries
            .iter()
            .rev()
            .find_map(|entry| match &entry.kind {
                EntryKind::Turn(_) => Some(false),
                EntryKind::User { text, .. } if scheduled::is_delivery(text) => Some(true),
                _ => None,
            })
            .unwrap_or(chat.truncated);
        Some(Self {
            endpoint: endpoint.clone(),
            cursor,
            session: session.to_owned(),
            after: chat.last_entry_id(),
            private_turn,
        })
    }

    /// Copy only the eligible fields while the provider owns the transcript.
    /// The worker must release its lock before calling Pending::finish.
    pub fn collect(
        &self,
        endpoint: &EndpointId,
        cursor: Cursor,
        chat: &Transcript,
    ) -> Option<Pending> {
        if endpoint != &self.endpoint
            || cursor.epoch != self.cursor.epoch
            || cursor.seq < self.cursor.seq
            || chat.session.as_ref()?.id != self.session
        {
            return None;
        }
        // Never copy earlier turns under the provider lock, even if their text changes later.
        let start = self
            .after
            .map_or(0, |id| chat.entries.partition_point(|entry| entry.id <= id));
        let mut lines = Vec::with_capacity(chat.entries.len() - start);
        // If truncation lost the start of a turn, wait for a known boundary.
        let mut private = self.private_turn || (chat.truncated && start == 0);
        for entry in &chat.entries[start..] {
            let line = match &entry.kind {
                EntryKind::Turn(_) => {
                    private = false;
                    continue;
                },
                EntryKind::User { text, .. } if scheduled::is_delivery(text) => {
                    private = true;
                    continue;
                },
                _ if private => continue,
                // The v0 viewer labels every user entry as Owner.
                EntryKind::User {
                    text,
                    files,
                    guest: None,
                    ..
                } => Line::User(text.clone(), *files),
                EntryKind::Agent { text } => Line::Agent(text.clone()),
                _ => continue,
            };
            lines.push((entry.id, line));
        }
        Some(Pending {
            endpoint: endpoint.clone(),
            cursor,
            lines,
            transcript: Transcript {
                agent: chat.agent.clone(),
                // Binding needs only the session id. Keep paths, titles and the
                // potentially large map of restored entries out of the feed.
                session: Some(SessionInfo {
                    id: self.session.clone(),
                    restored_entries: Default::default(),
                    can_steer: false,
                    continued: None,
                    cwd: None,
                    title: None,
                }),
                status: chat.status.clone(),
                truncated: chat.truncated && start == 0 && !chat.entries.is_empty(),
                ..Transcript::default()
            },
        })
    }
}

enum Line {
    // keep-sorted start
    Agent(String),
    User(String, usize),
    // keep-sorted end
}

/// Private input to redaction. This cannot be sent to the gateway.
pub struct Pending {
    endpoint: EndpointId,
    cursor: Cursor,
    transcript: Transcript,
    lines: Vec<(EntryId, Line)>,
}

impl Pending {
    /// Strip app context and invitations and neutralize viewer components
    /// before constructing a snapshot that can leave the provider.
    pub fn finish(mut self) -> Snapshot {
        self.transcript.entries.reserve(self.lines.len());
        for (id, line) in self.lines {
            let kind = match line {
                Line::User(text, files) => {
                    if auto::told(&text).0 == Some(auto::Sender::Auto) {
                        continue;
                    }
                    let (_, prompt) = moonframe_chat_view::unframe(&text);
                    let body = if prompt.len() == text.len() {
                        text
                    } else {
                        prompt.to_owned()
                    };
                    EntryKind::User {
                        text: text::public(body),
                        files,
                        guest: None,
                        note: None,
                    }
                },
                Line::Agent(text) => EntryKind::Agent {
                    text: text::agent(text),
                },
            };
            self.transcript.entries.push(Entry { id, kind });
        }
        Snapshot {
            endpoint: self.endpoint,
            cursor: self.cursor,
            transcript: Arc::new(self.transcript),
        }
    }
}

pub struct Live {
    approval: Option<std::sync::mpsc::Sender<bool>>,
    updates: mpsc::Sender<()>,
    _stop: oneshot::Sender<()>,
}

impl Live {
    /// The source runs on the sharing thread. Multiple notifications before
    /// the next read cost one snapshot, with no queue of transcripts.
    pub fn start(
        relays: Vec<Relay>,
        read: impl Fn() -> Option<Snapshot> + Send + 'static,
        report: impl Fn(Event<'_>) + Send + 'static,
    ) -> Result<Self, Error> {
        let (approval, confirmed) = std::sync::mpsc::channel();
        let (updates, changed) = mpsc::channel(1);
        let (stop, stopped) = oneshot::channel();
        thread::Builder::new()
            .name("simple-share".into())
            .spawn(move || {
                // Never start a relay session until the chat program has
                // acknowledged the agent's sharing notice on this connection.
                let result = match confirmed.recv_timeout(std::time::Duration::from_secs(10)) {
                    Ok(true) => run(relays, read, &report, changed, stopped),
                    _ => Err(Error::Unconfirmed),
                };
                report(Event::Ended(result));
            })?;
        Ok(Self {
            approval: Some(approval),
            updates,
            _stop: stop,
        })
    }

    pub fn acknowledge(&mut self, accepted: bool) {
        if let Some(approval) = self.approval.take() {
            let _ = approval.send(accepted);
        }
    }

    pub fn changed(&self) {
        let _ = self.updates.try_send(());
    }
}

async fn create(
    owner: &Owner,
    feed: watch::Receiver<Option<Snapshot>>,
) -> Result<sheprd_share::ShareId, Error> {
    // Source already excludes everything before the click. A second cutoff
    // would lose messages received while awaiting the sharing notice.
    Ok(owner
        .create(feed, History::All, Content::default(), MAX_LIFETIME)
        .await?)
}

fn run(
    relays: Vec<Relay>,
    read: impl Fn() -> Option<Snapshot>,
    report: impl Fn(Event<'_>),
    changed: mpsc::Receiver<()>,
    stopped: oneshot::Receiver<()>,
) -> Result<(), Error> {
    // Shares end with the app. Never reuse a previous run's grants.
    let dir = tempfile::tempdir()?;
    let owner = Owner::open(&dir.path().join("sharing"))?;
    let runtime = Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        let (source, feed) = watch::channel(Some(read().ok_or(Error::Disconnected)?));
        let id = create(&owner, feed).await?;
        let serve = async {
            let (endpoint, connection) = connect(relays).await?;
            let session = Session {
                owner: &owner,
                id,
                endpoint: &endpoint,
                connection,
            };
            session.serve(source, changed, read, report).await
        };
        until_stopped(&owner, id, stopped, serve).await
    })
}

// Probe both regions only on an explicit start. Only the winning relay
// gets a listener. An explicit private relay is the sole candidate.
async fn connect(relays: Vec<Relay>) -> Result<(Endpoint, quinn::Connection), Error> {
    let mut attempts = tokio::task::JoinSet::new();
    for relay in relays {
        attempts.spawn(async move {
            let (connection, info) = client::reach_share(&relay.endpoint, Some(relay.pin)).await?;
            if info.listen_token {
                return Err(client::Error::ListenTokenRequired);
            }
            Ok((relay.endpoint, connection))
        });
    }
    let mut last = Error::Unavailable;
    while let Some(result) = attempts.join_next().await {
        match result {
            Ok(Ok(connected)) => return Ok(connected),
            Ok(Err(error)) => last = Error::Relay(error),
            Err(_) => continue,
        }
    }
    Err(last)
}

async fn until_stopped(
    owner: &Owner,
    id: sheprd_share::ShareId,
    stopped: oneshot::Receiver<()>,
    serve: impl Future<Output = Result<(), Error>>,
) -> Result<(), Error> {
    let result = tokio::select! {
        biased;
        _ = stopped => Ok(()),
        result = serve => result,
    };
    owner.stop(id).await?;
    result
}

struct Session<'a> {
    owner: &'a Owner,
    id: sheprd_share::ShareId,
    endpoint: &'a Endpoint,
    connection: quinn::Connection,
}

impl Session<'_> {
    async fn serve(
        self,
        source: watch::Sender<Option<Snapshot>>,
        mut changed: mpsc::Receiver<()>,
        read: impl Fn() -> Option<Snapshot>,
        report: impl Fn(Event<'_>),
    ) -> Result<(), Error> {
        let invite = self.owner.invite(self.id).await?;
        let route = Arc::new(Route::new()?);
        let (serving, _) = Arc::clone(&route)
            .listen(
                self.connection,
                &[],
                self.owner.access(self.id),
                Publish::default(),
            )
            .await?;
        let offer = route.offer(invite.grant).await?;
        let link = link::encode(self.endpoint, &invite, &offer, false)?;
        source.send_replace(Some(read().ok_or(Error::Disconnected)?));
        if changed.is_closed() {
            return Ok(());
        }
        report(Event::Ready {
            link: link.expose_secret(),
            expires_ms: invite.expires_ms,
        });
        let (_stop, stopped) = watch::channel(false);
        let serving = serving.run(stopped);
        tokio::pin!(serving);
        loop {
            tokio::select! {
                result = &mut serving => return Ok(result?),
                update = changed.recv() => {
                    if update.is_none() {
                        return Ok(());
                    }
                    source.send_replace(Some(read().ok_or(Error::Disconnected)?));
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
