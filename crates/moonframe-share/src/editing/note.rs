//! A temporary shared text in Simple. Connections use the same pinned
//! Sheprd relay as document editing but a separate authenticated protocol.
//! Only the owner's event loop assigns ids, mutates text and sends rosters.

// keep-sorted start
mod door;
pub mod github;
mod model;
// keep-sorted end
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;

pub use {
    crate::editing::server::RevocationError,
    door::{Ask, Door},
    model::{Frame, Input, Reply},
};

use {
    crate::{
        Relay,
        editing::{
            Error, Server, admit,
            link::{Offer, signing_key},
            note::{
                door::{Check, Entrant},
                github::{Account, Accounts, Problem, valid_login},
                model::{LIMIT, MAX_PEOPLE, Room, valid_name},
            },
            server::OPEN_TIMEOUT,
            wire::DEADLINE,
        },
    },
    secrecy::{ExposeSecret, SecretString},
    serde::{Serialize, de::DeserializeOwned},
    sheprd_relay::client,
    sheprd_share::{MAX_LIFETIME, gateway::io},
    sheprd_tunnel::{Initiator, Keys, stream},
    std::{collections::BTreeMap, sync::Arc, thread, time::Duration},
    tokio::{
        io::{AsyncRead, AsyncWrite, join},
        sync::{mpsc, oneshot},
        task::JoinSet,
        time::timeout,
    },
};

const RUNTIME_DRAIN: Duration = Duration::from_millis(250);
const HELLO: &[u8] = b"simple/note/1";
const PREFIX: &str = "simple://note/v1/share/#";
// An invitation that checks who uses it. An older Simple refuses it whole.
const CHECKED_HELLO: &[u8] = b"simple/note/2";
const CHECKED_PREFIX: &str = "simple://note/v2/share/#";
// Two strings of LIMIT bytes, even if JSON escapes every byte.
const MAX_FRAME: usize = 12 * LIMIT + 4096;

pub enum Command {
    // keep-sorted start
    /// The host's answer to the guest who knocked under this id.
    Admit(u32, bool),
    Door(Ask),
    Input(Input),
    Invite,
    /// Only for this GitHub login.
    InviteAccount(String),
    Remove(u32),
    // keep-sorted end
}

pub enum Event {
    // keep-sorted start
    Door(Door),
    Ended,
    Frame(Frame),
    Invitation(Invitation),
    InviteFailed,
    /// Someone signed in with an account the invitation is not for.
    Knock {
        id: u32,
        name: String,
        login: String,
        invited: String,
    },
    /// Nobody waits under this id any more.
    KnockEnded(u32),
    NoAccount(Problem),
    RevocationFailed(RevocationError),
    // keep-sorted end
}

/// A registered link cannot admit anyone until the clipboard accepts it.
/// Dropping the callback also releases the registration.
pub struct Invitation {
    pub link: SecretString,
    copied: oneshot::Sender<()>,
}

impl Invitation {
    pub fn finish(self, copied: bool) -> bool {
        copied && self.copied.send(()).is_ok()
    }
}

enum Connection {
    // keep-sorted start
    Guest(stream::Tunnel, bool),
    Host(Server),
    // keep-sorted end
}

pub struct Session {
    commands: mpsc::Sender<Command>,
    _stop: oneshot::Sender<()>,
    done: std::sync::mpsc::Receiver<()>,
}

impl Session {
    /// No link starts a new, empty room. No chat or mod data is imported.
    /// With `accounts`, its invitations check who uses them.
    pub fn start(
        relays: Vec<Relay>,
        name: String,
        link: Option<SecretString>,
        accounts: Option<Arc<dyn Accounts>>,
        notify: impl Fn(Event) + Send + 'static,
    ) -> Result<Self, Error> {
        if !valid_name(&name) {
            return Err(Error::Invitation);
        }
        Self::spawn(name, accounts, notify, async move {
            match link {
                Some(link) => connect(&relays, &link).await,
                None => Server::listen(relays).await.map(Connection::Host),
            }
        })
    }

    fn spawn(
        name: String,
        accounts: Option<Arc<dyn Accounts>>,
        notify: impl Fn(Event) + Send + 'static,
        open: impl Future<Output = Result<Connection, Error>> + Send + 'static,
    ) -> Result<Self, Error> {
        let (commands, rx) = mpsc::channel(32);
        let (stop, stopped) = oneshot::channel();
        let (finished, done) = std::sync::mpsc::channel();
        thread::Builder::new()
            .name("simple-note".into())
            .spawn(move || {
                if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    runtime.block_on(run_session(name, accounts, rx, stopped, &notify, open));
                    // DNS and HTTP discovery can outlive a cancelled future. Do not
                    // hold the panel open waiting for a blocking system call.
                    runtime.shutdown_timeout(RUNTIME_DRAIN);
                }
                notify(Event::Ended);
                let _ = finished.send(());
            })
            .map_err(|_| Error::Setup)?;
        Ok(Self {
            commands,
            _stop: stop,
            done,
        })
    }

    /// Cancel immediately. Only provider shutdown needs to wait for cleanup.
    pub fn stop(self) -> std::sync::mpsc::Receiver<()> {
        self.done
    }

    pub fn ended(&self) -> bool {
        self.commands.is_closed()
    }

    pub fn send(&self, cmd: Command) -> Result<(), Error> {
        // Leave room for edits, blur and invite requests during a drag.
        if matches!(cmd, Command::Input(Input::Point { caret: Some(_), .. }))
            && self.commands.capacity() <= 4
            && !self.commands.is_closed()
        {
            return Ok(());
        }
        self.commands.try_send(cmd).map_err(|_| Error::Closed)
    }
}

async fn run_session(
    name: String,
    accounts: Option<Arc<dyn Accounts>>,
    rx: mpsc::Receiver<Command>,
    mut stopped: oneshot::Receiver<()>,
    notify: &impl Fn(Event),
    open: impl Future<Output = Result<Connection, Error>>,
) {
    let mut connection = tokio::select! {
        biased;
        _ = &mut stopped => return,
        result = timeout(OPEN_TIMEOUT, open) => match result {
            Ok(Ok(connection)) => connection,
            _ => return,
        },
    };
    let run = async {
        match &mut connection {
            Connection::Guest(tunnel, checked) => {
                let mut rx = rx;
                let name = if *checked {
                    door::guest(&mut tunnel.io, &mut rx, notify).await?;
                    None
                } else {
                    Some(name)
                };
                guest(&mut tunnel.io, name, rx, notify).await
            },
            Connection::Host(server) => owner(server, name, accounts, rx, notify).await,
        }
    };
    tokio::select! {
        biased;
        _ = stopped => {},
        _ = timeout(MAX_LIFETIME, run) => {},
    }
    // Complete the relay exchange before shutting down the private runtime.
    match connection {
        Connection::Guest(tunnel, _) => {
            let _ = tunnel.close().await;
        },
        Connection::Host(server) => {
            if let Err(reason) = server.finish().await {
                notify(Event::RevocationFailed(reason));
            }
        },
    }
}

async fn connect(relays: &[Relay], link: &SecretString) -> Result<Connection, Error> {
    let checked = link.expose_secret().starts_with(CHECKED_PREFIX);
    let (offer, relay) = Offer::decode_for(link.expose_secret(), relays, prefix(checked))?;
    let connection = client::reach_pinned(&relay.endpoint, Some(relay.pin)).await?;
    let tunnel = dial(offer, &connection, hello(checked)).await?;
    Ok(Connection::Guest(tunnel, checked))
}

fn prefix(checked: bool) -> &'static str {
    if checked {
        CHECKED_PREFIX
    } else {
        PREFIX
    }
}

fn hello(checked: bool) -> &'static [u8] {
    if checked {
        CHECKED_HELLO
    } else {
        HELLO
    }
}

async fn dial(
    offer: Offer,
    connection: &quinn::Connection,
    hello: &[u8],
) -> Result<stream::Tunnel, Error> {
    timeout(DEADLINE, async {
        let (send, recv) = client::dial(connection, offer.route, &offer.dial).await?;
        let (initiator, first) =
            Initiator::session(&offer.guest, &offer.host, offer.route.as_bytes())?;
        let mut tunnel =
            stream::connect(join(recv, send), initiator, &first, offer.host.x25519()).await?;
        io::write(&mut tunnel.io, hello, hello.len()).await?;
        Ok(tunnel)
    })
    .await
    .map_err(|_| Error::Timeout)?
}

async fn write<T: Serialize>(io: &mut (impl AsyncWrite + Unpin), value: &T) -> Result<(), Error> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::Protocol)?;
    timeout(DEADLINE, io::write(io, &bytes, MAX_FRAME))
        .await
        .map_err(|_| Error::Timeout)??;
    Ok(())
}

async fn read<T: DeserializeOwned>(io: &mut (impl AsyncRead + Unpin)) -> Result<T, Error> {
    let bytes = io::read(io, MAX_FRAME).await?;
    serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)
}

async fn guest(
    io: &mut (impl AsyncRead + AsyncWrite + Unpin),
    // None once the door settled it.
    name: Option<String>,
    mut commands: mpsc::Receiver<Command>,
    notify: &impl Fn(Event),
) -> Result<(), Error> {
    if let Some(name) = name {
        write(io, &name).await?;
    }
    let (mut reader, mut writer) = tokio::io::split(io);
    let receive = async {
        let mut me = None;
        let mut revision = None;
        let mut budget = crate::editing::wire::Bucket::new(2048, 1200);
        let mut confirmed = String::new();
        loop {
            // Only the initial roster is time-sensitive. An editor can sit idle.
            let frame: Frame = match me {
                None => timeout(DEADLINE, read(&mut reader))
                    .await
                    .map_err(|_| Error::Timeout)??,
                Some(_) => read(&mut reader).await?,
            };
            // Never let a remote host send arbitrary shell messages or
            // invalid byte offsets to the UI.
            let text = frame.text.as_deref().unwrap_or(&confirmed);
            if !budget.take(1)
                || text.len() > LIMIT
                || frame.me == 0
                || frame.people.len() > MAX_PEOPLE
                || !frame.people.first().is_some_and(|p| p.id == 0)
                || !frame.people.windows(2).all(|w| w[0].id < w[1].id)
                || frame.reply.is_some() && frame.text.is_none()
                || revision.is_some_and(|last| {
                    frame.revision < last || (frame.text.is_none() && frame.revision != last)
                })
                || me.is_none() && frame.text.is_none()
                || me.is_some_and(|id| id != frame.me)
                || !frame.people.iter().any(|p| p.id == frame.me)
                || frame.people.iter().any(|p| {
                    !valid_name(&p.name)
                        || !p.login.as_deref().is_none_or(valid_login)
                        || p.caret.is_some_and(|at| !text.is_char_boundary(at))
                })
            {
                return Err(Error::Protocol);
            }
            me = Some(frame.me);
            revision = Some(frame.revision);
            if let Some(text) = &frame.text {
                confirmed.clone_from(text);
            }
            notify(Event::Frame(frame));
        }
    };
    let send = async {
        while let Some(command) = commands.recv().await {
            if let Command::Input(input) = command {
                write(&mut writer, &input).await?;
            }
        }
        Err(Error::Closed)
    };
    tokio::select! {
        result = receive => result,
        result = send => result,
    }
}

enum Incoming {
    // keep-sorted start
    Input(u32, Input),
    Invite(Option<Account>),
    Join(u32, Entrant, Peer),
    Knock(u32, Account, oneshot::Sender<bool>),
    // keep-sorted end
}

struct Peer {
    frames: mpsc::Sender<Frame>,
    /// Came through the door, so its Simple knows of logins.
    checked: bool,
}

impl Peer {
    fn show(&self, mut frame: Frame) -> bool {
        if !self.checked {
            for person in &mut frame.people {
                person.login = None;
            }
        }
        self.frames.try_send(frame).is_ok()
    }
}

async fn invite(
    server: &Server,
    check: Option<Check>,
    id: u32,
    inbox: mpsc::Sender<Incoming>,
    tasks: &mut JoinSet<u32>,
) -> Result<Invitation, Error> {
    let keys = Arc::new(Keys::generate()?);
    let route = server.route;
    let offer = Offer {
        route,
        host: keys.identity(),
        dial: signing_key()?,
        guest: Keys::generate()?,
    };
    let link = offer.encode_for(&server.endpoint, prefix(check.is_some()))?;
    let (mut mailbox, slot) = server.register(client::public(&offer.dial)).await?;
    let expected = offer.guest.identity().x25519();
    let (copied, confirmed) = oneshot::channel();
    tasks.spawn(async move {
        if !matches!(timeout(DEADLINE, confirmed).await, Ok(Ok(()))) {
            return id;
        }
        let hello = hello(check.is_some());
        if let Ok(mut tunnel) = admit(&mut mailbox, route, keys, expected, hello, None).await {
            // Removing this key also terminates its active relay session.
            // Keep the registration while refusing any replay of the link.
            let serving = peer(&mut tunnel.io, id, check, inbox);
            tokio::pin!(serving);
            loop {
                tokio::select! {
                    _ = &mut serving => break,
                    next = mailbox.dials.recv() => if next.is_none() { break },
                }
            }
            drop(slot);
        }
        id
    });
    Ok(Invitation { link, copied })
}

async fn peer(
    io: &mut stream::TunnelIo,
    id: u32,
    check: Option<Check>,
    inbox: mpsc::Sender<Incoming>,
) -> Result<(), Error> {
    let checked = check.is_some();
    let entrant = match check {
        Some(check) => door::host(io, id, check, &inbox).await?,
        None => Entrant {
            name: timeout(DEADLINE, read::<String>(io))
                .await
                .map_err(|_| Error::Timeout)??,
            login: None,
        },
    };
    if !valid_name(&entrant.name) {
        return Err(Error::Protocol);
    }
    let (frames, mut output) = mpsc::channel(32);
    inbox
        .send(Incoming::Join(id, entrant, Peer { frames, checked }))
        .await
        .map_err(|_| Error::Closed)?;
    let (mut reader, mut writer) = tokio::io::split(io);
    let receive = async {
        let mut budget = crate::editing::wire::Bucket::new(192, 144);
        let mut edits = crate::editing::wire::Bucket::new(64, 32);
        loop {
            let input: Input = read(&mut reader).await?;
            if !budget.take(1) || (matches!(input, Input::Edit { .. }) && !edits.take(1)) {
                return Err(Error::Protocol);
            }
            inbox
                .try_send(Incoming::Input(id, input))
                .map_err(|_| Error::Closed)?;
        }
    };
    let transmit = async {
        while let Some(frame) = output.recv().await {
            write(&mut writer, &frame).await?;
        }
        Err(Error::Closed)
    };
    tokio::select! {
        result = receive => result,
        result = transmit => result,
    }
}

async fn owner(
    server: &Server,
    name: String,
    accounts: Option<Arc<dyn Accounts>>,
    mut commands: mpsc::Receiver<Command>,
    notify: &impl Fn(Event),
) -> Result<(), Error> {
    let mut room = Room::default();
    room.enter(0, name.clone(), None)?;
    notify(Event::Frame(room.frame(0, true, None)));
    let mut peers = BTreeMap::<u32, Peer>::new();
    let mut knocking = BTreeMap::<u32, oneshot::Sender<bool>>::new();
    let mut invited = BTreeMap::<u32, String>::new();
    // Found off this loop: GitHub may take seconds to answer.
    let mut lookups = JoinSet::new();
    let (inbox, mut incoming) = mpsc::channel(64);
    let mut tasks = JoinSet::new();
    let mut next = 0u32;
    loop {
        let action = tokio::select! {
            _ = server.closed() => return Err(Error::Closed),
            local = commands.recv() => match local.ok_or(Error::Closed)? {
                Command::Input(input) => Some(Incoming::Input(0, input)),
                Command::InviteAccount(login) => {
                    match &accounts {
                        Some(accounts) => {
                            lookups.spawn(door::find(Arc::clone(accounts), login));
                        },
                        None => notify(Event::NoAccount(Problem::Unavailable)),
                    }
                    continue;
                },
                Command::Invite => {
                    Some(Incoming::Invite(None))
                },
                Command::Admit(id, allow) => {
                    if let Some(answer) = knocking.remove(&id) {
                        let _ = answer.send(allow);
                        notify(Event::KnockEnded(id));
                    }
                    continue;
                },
                // Gone from the room at once. Its connection follows.
                Command::Remove(id) => {
                    if id == 0 || !room.leave(id) {
                        continue;
                    }
                    peers.remove(&id);
                    None
                },
                Command::Door(_) => continue,
            },
            Some(found) = lookups.join_next(), if !lookups.is_empty() => {
                match found.unwrap_or(Err(Problem::Unavailable)) {
                    Ok(account) => Some(Incoming::Invite(Some(account))),
                    Err(why) => {
                        notify(Event::NoAccount(why));
                        continue;
                    },
                }
            },
            msg = incoming.recv() => msg,
            Some(ended) = tasks.join_next(), if !tasks.is_empty() => {
                let id = ended.map_err(|_| Error::Closed)?;
                peers.remove(&id);
                invited.remove(&id);
                if knocking.remove(&id).is_some() {
                    notify(Event::KnockEnded(id));
                }
                if !room.leave(id) {
                    continue;
                }
                None
            }
        };
        let motion = matches!(
            action,
            Some(Incoming::Input(_, Input::Point { caret: Some(_), .. }))
        );
        let mut joined = None;
        let mut reply = None;
        let mut author = 0;
        match action {
            Some(Incoming::Invite(account)) => {
                if tasks.len() >= MAX_PEOPLE - 1 {
                    notify(Event::InviteFailed);
                    continue;
                }
                next = next.checked_add(1).ok_or(Error::Closed)?;
                if let Some(account) = &account {
                    invited.insert(next, account.login.clone());
                }
                let check = accounts.clone().map(|accounts| Check {
                    accounts,
                    account,
                    host: name.clone(),
                });
                match invite(server, check, next, inbox.clone(), &mut tasks).await {
                    Ok(invitation) => notify(Event::Invitation(invitation)),
                    Err(_) => notify(Event::InviteFailed),
                }
                continue;
            },
            Some(Incoming::Join(id, entrant, peer)) => {
                if peer.frames.is_closed() || room.enter(id, entrant.name, entrant.login).is_err() {
                    continue;
                }
                joined = Some(id);
                peers.insert(id, peer);
            },
            Some(Incoming::Knock(id, account, answer)) => {
                if answer.is_closed() {
                    continue;
                }
                knocking.insert(id, answer);
                notify(Event::Knock {
                    id,
                    name: account.name,
                    login: account.login,
                    invited: invited.get(&id).cloned().unwrap_or_default(),
                });
                continue;
            },
            Some(Incoming::Input(id, input)) => {
                author = id;
                match room.apply(id, input) {
                    Ok(outcome) => reply = outcome,
                    Err(_) if id != 0 => {
                        peers.remove(&id);
                        if !room.leave(id) {
                            continue;
                        }
                    },
                    Err(error) => return Err(error),
                }
            },
            None => {},
        }
        let changed = reply == Some(Reply::Applied);
        let frame = |id| {
            room.frame(
                id,
                changed || joined == Some(id) || (author == id && reply.is_some()),
                reply.filter(|_| id == author),
            )
        };
        notify(Event::Frame(frame(0)));
        // A slow reader cannot block the room. Closing its mailbox makes
        // its connection task end and broadcasts the departure.
        peers.retain(|id, peer| (motion && peer.frames.capacity() <= 4) || peer.show(frame(*id)));
    }
}
