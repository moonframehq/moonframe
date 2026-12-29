//! Read-only links to a running Simple chat. A link owns its relay task.
//! Dropping it stops setup or serving without waiting on the UI thread.

use {
    herdr_chat_protocol::{Cursor, EndpointId, Entry, EntryId, EntryKind, SessionInfo, Transcript},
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

/// The invitation belongs only in the initiating window's reply.
pub enum Event<'a> {
    Ready { link: &'a str, expires_ms: u64 },
    Ended(Result<(), Error>),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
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
}

impl Source {
    pub fn capture(endpoint: &EndpointId, cursor: Cursor, chat: &Transcript) -> Option<Self> {
        let session = &chat.session.as_ref()?.id;
        if session.is_empty() || (chat.truncated && chat.entries.is_empty()) {
            return None;
        }
        Some(Self {
            endpoint: endpoint.clone(),
            cursor,
            session: session.clone(),
            after: chat.last_entry_id(),
        })
    }

    /// Only text is eligible. Simple embeds app context in user messages, which
    /// the shared-session filter otherwise treats as plain user text.
    pub fn snapshot(
        &self,
        endpoint: &EndpointId,
        cursor: Cursor,
        chat: &Transcript,
    ) -> Option<Snapshot> {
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
        let entries = chat.entries[start..]
            .iter()
            .filter_map(|entry| {
                let kind = match &entry.kind {
                    EntryKind::User { text, files, .. } => EntryKind::User {
                        text: moonframe_chat_view::unframe(text).1.to_owned(),
                        files: *files,
                        guest: None,
                        note: None,
                    },
                    EntryKind::Agent { text } => EntryKind::Agent { text: text.clone() },
                    _ => return None,
                };
                Some(Entry { id: entry.id, kind })
            })
            .collect();
        Some(Snapshot {
            endpoint: endpoint.clone(),
            cursor,
            transcript: Arc::new(Transcript {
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
                entries,
                ..Transcript::default()
            }),
        })
    }
}

pub struct Live {
    updates: mpsc::Sender<()>,
    _stop: oneshot::Sender<()>,
}

impl Live {
    /// The source runs on the sharing thread. Multiple notifications before
    /// the next read cost one snapshot, with no queue of transcripts.
    pub fn start(
        relay: Relay,
        read: impl Fn() -> Option<Snapshot> + Send + 'static,
        report: impl Fn(Event<'_>) + Send + 'static,
    ) -> Result<Self, Error> {
        let (updates, changed) = mpsc::channel(1);
        let (stop, stopped) = oneshot::channel();
        thread::Builder::new()
            .name("simple-share".into())
            .spawn(move || {
                let result = run(relay, read, &report, changed, stopped);
                report(Event::Ended(result));
            })?;
        Ok(Self {
            updates,
            _stop: stop,
        })
    }

    pub fn changed(&self) {
        let _ = self.updates.try_send(());
    }

    pub fn ended(&self) -> bool {
        self.updates.is_closed()
    }
}

fn run(
    relay: Relay,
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
        let id = owner
            .create(feed, History::FromNow, Content::default(), MAX_LIFETIME)
            .await?;
        let serve = async {
            let (connection, info) = client::reach_share(&relay.endpoint, Some(relay.pin)).await?;
            if info.listen_token {
                return Err(client::Error::ListenTokenRequired.into());
            }
            let session = Session {
                owner: &owner,
                id,
                endpoint: &relay.endpoint,
                connection,
            };
            session.serve(source, changed, read, report).await
        };
        until_stopped(&owner, id, stopped, serve).await
    })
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
