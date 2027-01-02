//! Native editing over a dedicated Sheprd relay route.
//! The legacy chat listener and its read-only credentials never reach this API.
//! Run on a background Tokio runtime, off the window thread.

// keep-sorted start
mod link;
pub mod note;
mod retry;
mod server;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
mod wire;
// keep-sorted end

pub use {
    server::Server,
    wire::{Edit, Outcome},
};

use {
    crate::{
        Relay,
        editing::{
            link::{Offer, signing_key},
            wire::{DEADLINE, HELLO, REQUEST, RESPONSE, Request, View},
        },
    },
    moonframe_sync::provider::editing::{Change, Editor, Grant, Invitations},
    secrecy::{ExposeSecret, SecretString},
    serde_json::Value,
    sheprd_relay::{RouteId, client},
    sheprd_share::{MAX_LIFETIME, gateway::io},
    sheprd_tunnel::{Initiator, Keys, Responder, stream},
    std::{sync::Arc, time::Duration},
    tokio::{
        io::join,
        task::{JoinHandle, JoinSet},
        time::timeout,
    },
};

const MAX_ADMIT_HANDSHAKES: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    // keep-sorted start
    #[error("Editing ended")]
    Closed,
    #[error("Invalid or untrusted editing invitation")]
    Invitation,
    #[error("Invalid editing message")]
    Protocol,
    #[error("Editing relay unavailable")]
    Relay(#[from] client::Error),
    #[error("Could not start editing")]
    Setup,
    #[error("Editing stream closed")]
    Stream(#[from] sheprd_share::Error),
    #[error("Editing timed out")]
    Timeout,
    #[error("Could not authenticate the editing tunnel")]
    Tunnel(#[from] sheprd_tunnel::Error),
    // keep-sorted end
}

// Dropping a Tokio task handle normally detaches it. Never let a pump
// continue draining plaintext after the owner stops sharing.
struct Tunnel {
    io: stream::TunnelIo,
    _pump: Abort,
}

impl Tunnel {
    fn new(tunnel: stream::Tunnel) -> Self {
        Self {
            io: tunnel.io,
            _pump: Abort(tunnel.task.abort_handle()),
        }
    }
}

struct Abort(tokio::task::AbortHandle);

impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One invitation, usable once. Keep this on the host for the whole session.
/// Dropping it revokes even queued edits and closes this guest's route.
#[must_use]
pub struct Host {
    link: SecretString,
    grant: Option<Grant>,
    slot: Option<tokio::sync::watch::Sender<()>>,
    task: JoinHandle<Result<(), Error>>,
}

impl Drop for Host {
    fn drop(&mut self) {
        drop(self.grant.take());
        drop(self.slot.take());
        self.task.abort();
    }
}

impl Host {
    /// A bearer credential. Only expose it for explicit delivery to the guest.
    pub fn invitation(&self) -> &SecretString {
        &self.link
    }

    pub fn ended(&self) -> bool {
        self.task.is_finished()
    }

    async fn listen(
        grant: Grant,
        editor: Editor,
        owner: &str,
        doc: &str,
        server: &Server,
        lifetime: Duration,
    ) -> Result<Self, Error> {
        let route = server.route;
        let keys = Arc::new(Keys::generate()?);
        let offer = Offer {
            route,
            host: keys.identity(),
            dial: signing_key()?,
            guest: Keys::generate()?,
        };
        let link = offer.encode(&server.endpoint)?;
        let dial = client::public(&offer.dial);
        let expected = offer.guest.identity().x25519();
        let (mut mailbox, slot) = server.register(dial).await?;
        let name = doc.to_owned();
        let doc_lock = server.doc_lock(owner, doc);
        let deadline = tokio::time::Instant::now() + lifetime;
        grant.expire_at(deadline.into_std());
        let task = tokio::spawn(async move {
            let session = async {
                let mut editor = editor;
                let mut tunnel = admit(
                    &mut mailbox,
                    route,
                    keys,
                    expected,
                    HELLO,
                    Some(&mut editor),
                )
                .await?;
                // A second dial with this invitation cannot take over.
                let serving = wire::serve(&mut tunnel.io, editor, name, doc_lock);
                tokio::pin!(serving);
                loop {
                    tokio::select! {
                        another = mailbox.dials.recv() => drop(another.ok_or(Error::Closed)?),
                        result = &mut serving => return result,
                    }
                }
            };
            tokio::time::timeout_at(deadline, session)
                .await
                .map_err(|_| Error::Timeout)?
        });
        Ok(Self {
            link,
            grant: Some(grant),
            slot: Some(slot),
            task,
        })
    }
}

async fn open(
    invitations: &Invitations,
    owner: &str,
    doc: &str,
    lifetime: Duration,
) -> Result<(Grant, Editor), Error> {
    if lifetime.is_zero() || lifetime > MAX_LIFETIME {
        return Err(Error::Invitation);
    }
    let (grant, mut editor) = invitations.invite(owner, doc).map_err(|_| Error::Closed)?;
    if timeout(DEADLINE, editor.next_change())
        .await
        .map_err(|_| Error::Timeout)?
        != Ok(Change::Opened)
    {
        return Err(Error::Closed);
    }
    Ok((grant, editor))
}

// A relay header alone is never authority to read or write. Require the
// pinned guest key and its first authenticated application record. A failed
// handshake cannot consume the invitation or identify another document.
async fn admit(
    mailbox: &mut server::Mailbox,
    route: RouteId,
    keys: Arc<Keys>,
    expected: [u8; 32],
    hello: &'static [u8],
    mut editor: Option<&mut Editor>,
) -> Result<Tunnel, Error> {
    let mut pending = JoinSet::new();
    loop {
        tokio::select! {
            change = async {
                match editor.as_deref_mut() {
                    Some(editor) => editor.next_change().await,
                    None => std::future::pending().await,
                }
            } => {
                if change != Ok(Change::Updated) {
                    return Err(Error::Closed);
                }
            }
            Some(result) = pending.join_next(), if !pending.is_empty() => {
                if let Ok(Ok(tunnel)) = result {
                    return Ok(tunnel);
                }
            }
            incoming = mailbox.dials.recv(), if pending.len() < MAX_ADMIT_HANDSHAKES => {
                let incoming = incoming.ok_or(Error::Closed)?;
                let keys = Arc::clone(&keys);
                pending.spawn(async move {
                    let handshake = async {
                        let responder = Responder::session(&keys, route.as_bytes())?;
                        let mut tunnel = Tunnel::new(
                            stream::accept(join(incoming.recv, incoming.send), responder, |remote| {
                                *remote == expected
                            })
                            .await?,
                        );
                        if io::read(&mut tunnel.io, hello.len()).await? != hello {
                            return Err(Error::Protocol);
                        }
                        Ok::<_, Error>(tunnel)
                    };
                    timeout(DEADLINE, handshake)
                        .await
                        .map_err(|_| Error::Timeout)?
                });
            }
        }
    }
}

/// A native editing connection. The current view has no executable content,
/// history or provider access. An idle wait can be cancelled for a local
/// edit. Cancelling a submitted edit closes the stream to prevent replay.
pub struct Guest {
    tunnel: Option<Channel>,
    view: View,
}

/// A native client can open multiple independent tunnels on a pinned relay
/// connection. Never share a tunnel, guest key or document between invitations.
pub struct Client {
    trusted: Vec<Relay>,
    connected: Option<(sheprd_relay::Endpoint, quinn::Connection)>,
}

impl Client {
    pub fn new(trusted: Vec<Relay>) -> Self {
        Self {
            trusted,
            connected: None,
        }
    }

    /// Match the invitation against trusted pins before any network activity.
    pub async fn join(&mut self, link: &SecretString) -> Result<Guest, Error> {
        let (offer, relay) = Offer::decode(link.expose_secret(), &self.trusted)?;
        if let Some((endpoint, connection)) = &self.connected
            && endpoint == &relay.endpoint
            && connection.close_reason().is_none()
        {
            match Guest::dial(offer, connection).await {
                Ok(guest) => return Ok(guest),
                Err(error) => {
                    if connection.close_reason().is_some()
                        || matches!(
                            error,
                            Error::Timeout
                                | Error::Relay(
                                    client::Error::Connection(_)
                                        | client::Error::Read(_)
                                        | client::Error::Write(_)
                                )
                        )
                    {
                        self.connected = None;
                    }
                    return Err(error);
                },
            }
        }
        let connection = timeout(
            server::OPEN_TIMEOUT,
            retry::connect(|| client::reach_pinned(&relay.endpoint, Some(relay.pin))),
        )
        .await
        .map_err(|_| Error::Timeout)??;
        let guest = Guest::dial(offer, &connection).await?;
        self.connected = Some((relay.endpoint.clone(), connection));
        Ok(guest)
    }
}

impl Guest {
    async fn dial(offer: Offer, connection: &quinn::Connection) -> Result<Self, Error> {
        timeout(DEADLINE, async {
            let (send, recv) = client::dial(connection, offer.route, &offer.dial).await?;
            let (initiator, first) =
                Initiator::session(&offer.guest, &offer.host, offer.route.as_bytes())?;
            let mut tunnel = Tunnel::new(
                stream::connect(join(recv, send), initiator, &first, offer.host.x25519()).await?,
            );
            io::write(&mut tunnel.io, HELLO, HELLO.len()).await?;
            let view = read(&mut tunnel.io).await?;
            if view.outcome != Outcome::Updated {
                return Err(Error::Protocol);
            }
            Ok(Self {
                tunnel: Some(Channel::start(tunnel)),
                view,
            })
        })
        .await
        .map_err(|_| Error::Timeout)?
    }

    pub fn value(&self) -> &Value {
        &self.view.value
    }

    pub fn revision(&self) -> u64 {
        self.view.revision
    }

    /// Wait for a pushed change. No periodic reads or refresh requests.
    pub async fn changed(&mut self) -> Result<(), Error> {
        let view = match self.tunnel.as_mut().ok_or(Error::Closed)?.next().await {
            Ok(view) if view.outcome == Outcome::Updated => view,
            Ok(_) => {
                self.tunnel = None;
                return Err(Error::Protocol);
            },
            Err(error) => {
                self.tunnel = None;
                return Err(error);
            },
        };
        self.view = view;
        Ok(())
    }

    /// Pass the revision shown when the user acted. A stale operation
    /// returns the current view and never retries against a different row.
    pub async fn edit(&mut self, revision: u64, edit: Edit) -> Result<Outcome, Error> {
        let bytes = serde_json::to_vec(&Request { revision, edit }).map_err(|_| Error::Protocol)?;
        if bytes.len() > REQUEST {
            return Err(Error::Protocol);
        }
        let mut tunnel = self.tunnel.take().ok_or(Error::Closed)?;
        timeout(DEADLINE, async {
            io::write(&mut tunnel.io, &bytes, REQUEST).await?;
            loop {
                self.view = tunnel.next().await?;
                if self.view.outcome != Outcome::Updated {
                    break;
                }
            }
            Ok::<_, Error>(())
        })
        .await
        .map_err(|_| Error::Timeout)??;
        self.tunnel = Some(tunnel);
        Ok(self.view.outcome)
    }
}

// A bounded reader owns partial frames across cancellation of Guest::changed.
struct Channel {
    io: tokio::io::WriteHalf<stream::TunnelIo>,
    incoming: tokio::sync::mpsc::Receiver<Result<View, Error>>,
    _reader: Abort,
    _pump: Abort,
}

impl Channel {
    fn start(tunnel: Tunnel) -> Self {
        let (mut reader, io) = tokio::io::split(tunnel.io);
        let (tx, incoming) = tokio::sync::mpsc::channel(1);
        let task = tokio::spawn(async move {
            loop {
                let frame = read(&mut reader).await;
                let closed = frame.is_err();
                if tx.send(frame).await.is_err() || closed {
                    return;
                }
            }
        });
        Self {
            io,
            incoming,
            _reader: Abort(task.abort_handle()),
            _pump: tunnel._pump,
        }
    }

    async fn next(&mut self) -> Result<View, Error> {
        self.incoming.recv().await.ok_or(Error::Closed)?
    }
}

async fn read(reader: &mut (impl tokio::io::AsyncRead + Unpin)) -> Result<View, Error> {
    let bytes = io::read(reader, RESPONSE).await?;
    serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)
}
