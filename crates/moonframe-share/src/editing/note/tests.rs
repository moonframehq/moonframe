//! A real local relay and the same encrypted clients as the desktop.
use {
    crate::{
        Relay,
        editing::{
            Error, Server,
            link::{Offer, signing_key},
            note::{
                Channel, Command, Connection, Event, Frame, Input, Invitation, OPEN_TIMEOUT,
                PREFIX, Reply, RevocationError, Session, dial, guest,
                model::{LIMIT, MAX_PEOPLE, Room},
                owner, read, run_session, write,
            },
            wire::DEADLINE,
        },
    },
    secrecy::{ExposeSecret, SecretString},
    sheprd_relay::{Endpoint, client, endpoint::decode_pin},
    std::{net::SocketAddr, time::Duration},
    tokio::{sync::mpsc, time::timeout},
};

mod room;

const PROMPT: Duration = Duration::from_secs(4);

fn edit(base: &str, text: &str) -> Input {
    Input::Edit {
        base: base.into(),
        text: text.into(),
        caret: text.len(),
    }
}

#[test]
fn simultaneous_typing_preserves_utf8_boundaries_and_refuses_overlaps() {
    let mut room = Room::default();
    room.enter(0, "Anna".into()).unwrap();
    room.enter(1, "Ben".into()).unwrap();
    let apply = Some(Reply::Applied);
    assert_eq!(room.apply(0, edit("", "café")).unwrap(), apply);
    room.apply(1, Input::Point {
        revision: 1,
        caret: Some(4),
    })
    .unwrap();
    assert_eq!(room.frame(1, false, None).people[1].caret, None);
    room.apply(1, Input::Point {
        revision: 1,
        caret: Some(5),
    })
    .unwrap();
    assert_eq!(room.apply(0, edit("café", "un café")).unwrap(), apply);
    assert_eq!(room.frame(0, false, None).people[1].caret, Some(8));
    assert_eq!(room.apply(1, edit("café", "café ☕")).unwrap(), apply);
    assert_eq!(
        room.frame(0, true, None).text.as_deref(),
        Some("un café ☕")
    );
    assert_eq!(
        room.apply(1, edit("un café ☕", "un thé ☕")).unwrap(),
        apply
    );
    assert_eq!(
        room.apply(0, edit("un café ☕", "un jus ☕")).unwrap(),
        Some(Reply::Conflict)
    );
    assert_eq!(room.frame(0, true, None).text.as_deref(), Some("un thé ☕"));
    assert!(
        room.apply(1, edit("", "x".repeat(LIMIT + 1).as_str()))
            .is_err()
    );
    assert!(room.enter(3, "\n".into()).is_err());
    assert!(room.leave(1));
    assert!(room.apply(1, edit("", "gone")).is_err());
}

#[test]
fn same_position_follows_host_order_and_cursor_motion_never_changes_text() {
    let mut room = Room::default();
    room.enter(0, "A".into()).unwrap();
    room.enter(1, "B".into()).unwrap();
    room.apply(0, edit("", "α")).unwrap();
    room.apply(1, edit("", "β")).unwrap();
    room.apply(1, Input::Point {
        revision: 1,
        caret: Some(0),
    })
    .unwrap();
    let frame = room.frame(0, true, None);
    assert_eq!(frame.text.as_deref(), Some("αβ"));
    assert_eq!(frame.revision, 2);
    assert_eq!(frame.people[1].caret, Some(4));
    room.apply(1, Input::Point {
        revision: 1,
        caret: None,
    })
    .unwrap();
    assert_eq!(room.frame(0, false, None).people[1].caret, None);
    room.apply(0, edit("αβ", "αβ!")).unwrap();
    room.apply(1, edit("αβ", "Qαβ")).unwrap();
    assert_eq!(room.frame(0, true, None).text.as_deref(), Some("Qαβ!"));
}

struct LocalRelay {
    config: Relay,
    addr: SocketAddr,
    hub: std::sync::Arc<sheprd_relay::hub::Hub>,
    running: tokio::task::JoinHandle<()>,
}

impl LocalRelay {
    fn new() -> Self {
        Self::with_options(sheprd_relay::Options::default())
    }

    fn with_options(options: sheprd_relay::Options) -> Self {
        let (socket, info) =
            sheprd_relay::bind_quic("127.0.0.1:0".parse().unwrap(), None, None).unwrap();
        let addr = socket.local_addr().unwrap();
        let config = Relay {
            endpoint: Endpoint::parse("https://example.org").unwrap(),
            pin: decode_pin(&info.pin).unwrap(),
        };
        let (_, hub) = sheprd_relay::app(&options, Some(info)).unwrap();
        let running = tokio::spawn(sheprd_relay::quic::run(socket, hub.clone()));
        Self {
            config,
            addr,
            hub,
            running,
        }
    }

    async fn wait_for_revocation(
        &self,
        route: sheprd_relay::RouteId,
        key: &sheprd_relay::wire::Key,
    ) {
        timeout(DEADLINE / 2, async {
            while self.hub.names_dial_key(route, key) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("invitation key still registered");
    }

    async fn server(&self) -> Server {
        let connection = client::connect(self.addr, self.config.pin).await.unwrap();
        Server::start(self.config.endpoint.clone(), connection)
            .await
            .unwrap()
    }
}

impl Drop for LocalRelay {
    fn drop(&mut self) {
        self.running.abort();
    }
}

struct Panel {
    channel: Channel,
    commands: mpsc::Sender<Command>,
    events: mpsc::Receiver<Event>,
    task: tokio::task::JoinHandle<Result<(), Error>>,
}

impl Panel {
    fn host(server: Server) -> Self {
        Self::open(server, Channel::Note)
    }

    fn open(server: Server, channel: Channel) -> Self {
        let (commands, rx) = mpsc::channel(16);
        let (tx, events) = mpsc::channel(16);
        let task = tokio::spawn(async move {
            let result = owner(&server, channel, "Anna".into(), rx, &|event| {
                tx.try_send(event).unwrap()
            })
            .await;
            server.finish().await.unwrap();
            result
        });
        Self {
            channel,
            commands,
            events,
            task,
        }
    }

    async fn frame(&mut self) -> Frame {
        match self.events.recv().await.unwrap() {
            Event::Frame(f) => f,
            _ => panic!("expected a frame"),
        }
    }

    async fn input(&self, input: Input) {
        self.commands.send(Command::Input(input)).await.unwrap();
    }

    async fn pending_offer(&mut self, relay: &Relay) -> (Invitation, Offer) {
        self.commands.send(Command::Invite).await.unwrap();
        let Event::Invitation(invitation) = self.events.recv().await.unwrap() else {
            panic!("invite")
        };
        let link = &invitation.link;
        let trusted = std::slice::from_ref(relay);
        assert!(Offer::decode(link.expose_secret(), trusted).is_err());
        let (offer, _) =
            Offer::decode_for(link.expose_secret(), trusted, self.channel.prefix()).unwrap();
        (invitation, offer)
    }

    async fn offer(&mut self, relay: &Relay) -> Offer {
        let (invitation, offer) = self.pending_offer(relay).await;
        assert!(invitation.finish(true));
        offer
    }

    async fn invite(
        &mut self,
        relay: &LocalRelay,
        name: &'static str,
    ) -> (Self, sheprd_relay::wire::Key) {
        let offer = self.offer(&relay.config).await;
        Self::join(relay, self.channel, offer, name).await
    }

    async fn join(
        relay: &LocalRelay,
        channel: Channel,
        offer: Offer,
        name: &'static str,
    ) -> (Self, sheprd_relay::wire::Key) {
        let key = client::public(&offer.dial);
        let connection = client::connect(relay.addr, relay.config.pin).await.unwrap();
        let tunnel = dial(offer, &connection, channel).await.unwrap();
        let (commands, rx) = mpsc::channel(16);
        let (tx, events) = mpsc::channel(16);
        let task = tokio::spawn(async move {
            let mut tunnel = tunnel;
            guest(&mut tunnel.io, channel, name.into(), rx, &|event| {
                tx.try_send(event).unwrap()
            })
            .await
        });
        (
            Self {
                channel,
                commands,
                events,
                task,
            },
            key,
        )
    }
}

#[tokio::test]
async fn a_silent_first_relay_leaves_time_to_open_the_second() {
    let relay = LocalRelay::new();
    let silent = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    silent.set_nonblocking(true).unwrap();
    let attempts = [silent.local_addr().unwrap(), relay.addr]
        .into_iter()
        .map(|addr| {
            let endpoint = relay.config.endpoint.clone();
            let pin = relay.config.pin;
            async move {
                let conn = client::connect(addr, pin).await?;
                Server::start(endpoint, conn).await
            }
        });
    let budget = Duration::from_secs(3);
    let server = timeout(budget, Server::first_available(attempts, budget))
        .await
        .expect("no time left for fallback")
        .unwrap();
    assert!(
        silent.recv_from(&mut [0; 2048]).is_ok(),
        "skipped first relay"
    );
    server.finish().await.unwrap();
}

#[tokio::test]
async fn failed_copies_release_every_guest_slot_and_revoke_the_key() {
    timeout(Duration::from_secs(15), async {
        let relay = LocalRelay::new();
        let server = relay.server().await;
        let route = server.route;
        let mut host = Panel::host(server);
        host.frame().await;
        for _ in 1..MAX_PEOPLE {
            let (invitation, offer) = host.pending_offer(&relay.config).await;
            let key = client::public(&offer.dial);
            assert!(relay.hub.names_dial_key(route, &key));
            assert!(!invitation.finish(false));
            relay.wait_for_revocation(route, &key).await;
        }
        let (mut guest, _) = host.invite(&relay, "Ben").await;
        assert_eq!(guest.frame().await.people.len(), 2);
        host.frame().await;
        drop(host.commands);
        assert!(matches!(host.task.await.unwrap(), Err(Error::Closed)));
        assert!(guest.task.await.unwrap().is_err());
    })
    .await
    .expect("failed invitation remained registered");
}

#[tokio::test]
async fn dropped_and_expired_copies_release_the_last_slot_and_reject_late_success() {
    timeout(DEADLINE * 2, async {
        let relay = LocalRelay::new();
        let server = relay.server().await;
        let route = server.route;
        let mut host = Panel::host(server);
        host.frame().await;
        // Reserve all but one guest slot with confirmed, unused invitations.
        for _ in 2..MAX_PEOPLE {
            host.offer(&relay.config).await;
        }

        let (dropped, offer) = host.pending_offer(&relay.config).await;
        let key = client::public(&offer.dial);
        assert!(relay.hub.names_dial_key(route, &key));
        drop(dropped);
        relay.wait_for_revocation(route, &key).await;

        let (mut expired, offer) = host.pending_offer(&relay.config).await;
        let key = client::public(&offer.dial);
        assert!(relay.hub.names_dial_key(route, &key));
        // Wait for the actual gate to close under virtual time. Resume real
        // time before waiting for the relay to process its network traffic.
        tokio::time::pause();
        timeout(DEADLINE + Duration::from_secs(1), expired.copied.closed())
            .await
            .expect("clipboard confirmation did not expire");
        tokio::time::resume();
        relay.wait_for_revocation(route, &key).await;
        assert!(!expired.finish(true));

        let (mut guest, _) = host.invite(&relay, "Ben").await;
        assert_eq!(guest.frame().await.people.len(), 2);
        host.frame().await;
        assert!(!relay.hub.names_dial_key(route, &key));
        drop(host.commands);
        assert!(matches!(host.task.await.unwrap(), Err(Error::Closed)));
        assert!(guest.task.await.unwrap().is_err());
    })
    .await
    .expect("abandoned copy retained the last guest slot");
}

#[tokio::test]
async fn encrypted_typing_presence_and_cursors_end_with_the_connection() {
    timeout(Duration::from_secs(12), async {
        let relay = LocalRelay::new();
        let server = relay.server().await;
        let route = server.route;
        let mut host = Panel::host(server);
        assert_eq!(host.frame().await.people.len(), 1);
        host.input(edit("", "Ship Friday")).await;
        assert_eq!(host.frame().await.reply, Some(Reply::Applied));
        let (mut ben, _) = host.invite(&relay, "Ben").await;
        assert_eq!(host.frame().await.people[1].name, "Ben");
        assert_eq!(ben.frame().await.text.unwrap(), "Ship Friday");
        let (mut cam, cam_key) = host.invite(&relay, "Cam").await;
        assert_eq!(host.frame().await.people.len(), 3);
        assert_eq!(cam.frame().await.me, 2);
        assert_eq!(ben.frame().await.people.len(), 3);
        ben.input(Input::Point {
            revision: 1,
            caret: Some(11),
        })
        .await;
        let cursors = cam.frame().await;
        assert_eq!(cursors.people[1].caret, Some(11));
        assert!(cursors.text.is_none());
        assert_eq!(host.frame().await.revision, 1);
        ben.frame().await;
        ben.input(edit("Ship Friday", "Ship Friday morning")).await;
        cam.input(edit("Ship Friday", "Ship on Friday")).await;
        for panel in [&mut host, &mut ben, &mut cam] {
            panel.frame().await;
            let latest = panel.frame().await;
            assert_eq!(latest.text.as_deref(), Some("Ship on Friday morning"));
            assert_eq!(latest.people[1].caret, Some(22));
        }
        ben.task.abort();
        assert_eq!(host.frame().await.people.len(), 2);
        assert!(cam.frame().await.people.iter().all(|p| p.name != "Ben"));
        let (mut dan, dan_key) = host.invite(&relay, "Dan").await;
        assert_eq!(host.frame().await.people.len(), 3);
        assert_eq!(dan.frame().await.people.len(), 3);
        let unused = host.offer(&relay.config).await;
        let keys = [cam_key, dan_key, client::public(&unused.dial)];
        assert!(keys.iter().all(|key| relay.hub.names_dial_key(route, key)));
        timeout(PROMPT, async {
            drop(host.commands);
            assert!(matches!(host.task.await.unwrap(), Err(Error::Closed)));
            assert!(keys.iter().all(|key| !relay.hub.names_dial_key(route, key)));
            assert!(cam.task.await.unwrap().is_err());
            assert!(dan.task.await.unwrap().is_err());
        })
        .await
        .expect("host shutdown must revoke every invitation and disconnect both guests promptly");
    })
    .await
    .expect("relay session stalled");
}

// Each panel owns its Tokio runtime, just as on the desktop. Sharing the
// relay's runtime with a panel would keep pumping QUIC after that panel exits.
#[tokio::test]
async fn leaving_and_ending_reach_peers_before_the_idle_timeout() {
    local_room(Channel::Note, departures).await;
}

type StartRoom<'a> =
    &'a dyn Fn(&str, Option<SecretString>, std::sync::mpsc::Sender<Event>) -> Session;

async fn local_room(channel: Channel, exercise: impl FnOnce(StartRoom<'_>) + Send + 'static) {
    let relay = LocalRelay::new();
    let addr = relay.addr;
    let pin = relay.config.pin;
    tokio::task::spawn_blocking(move || {
        exercise(&|name, link, events| {
            Session::spawn(
                name.into(),
                move |event| {
                    let _ = events.send(event);
                },
                async move {
                    let conn = client::connect(addr, pin).await?;
                    let endpoint = Endpoint::parse("https://example.org").unwrap();
                    if let Some(link) = link {
                        let trusted = [Relay { endpoint, pin }];
                        let (offer, _) =
                            Offer::decode_for(link.expose_secret(), &trusted, channel.prefix())?;
                        return dial(offer, &conn, channel)
                            .await
                            .map(|t| Connection::Guest(t, channel));
                    }
                    let server = Server::start(endpoint, conn).await?;
                    Ok(match channel {
                        Channel::Note => Connection::Host(server),
                        Channel::Group => Connection::Group(server),
                    })
                },
            )
            .unwrap()
        });
    })
    .await
    .unwrap();
}

#[test]
#[ignore = "exchanges synthetic notes through a public Sheprd relay"]
fn public_note_departure() {
    departures(&|name, link, events| {
        let mut trusted = Relay::public();
        if let Ok(endpoint) = std::env::var("MOONFRAME_TEST_RELAY") {
            trusted.retain(|relay| relay.endpoint.to_string() == endpoint);
            assert!(!trusted.is_empty(), "expected a built-in public relay URL");
        }
        if let Some(link) = &link {
            let (_, relay) = Offer::decode_for(link.expose_secret(), &trusted, PREFIX).unwrap();
            eprintln!("Joining through {}", relay.endpoint);
        }
        Session::start(trusted, name.into(), link, move |event| {
            let _ = events.send(event);
        })
        .unwrap()
    });
}

fn departures(start: StartRoom<'_>) {
    use std::{sync::mpsc, time::Instant};
    let wait = Duration::from_secs(15);
    let (events, host) = mpsc::channel();
    let owner = start("Anna", None, events);
    assert!(matches!(host.recv_timeout(wait), Ok(Event::Frame(_))));
    let join = |name| {
        owner.send(Command::Invite).unwrap();
        let Event::Invitation(invitation) = host.recv_timeout(wait).unwrap() else {
            panic!("expected a one-use invitation")
        };
        let link = invitation.link.clone();
        assert!(invitation.finish(true));
        let (events, guest) = mpsc::channel();
        let session = start(name, Some(link), events);
        let Event::Frame(joined) = guest.recv_timeout(wait).unwrap() else {
            panic!("guest could not join")
        };
        assert_eq!(joined.people.len(), 2);
        assert!(matches!(host.recv_timeout(wait), Ok(Event::Frame(_))));
        (session, guest, joined)
    };
    let (ben, _events, _) = join("Ben");
    ben.send(Command::Input(edit("", "Friday"))).unwrap();
    let Event::Frame(updated) = host.recv_timeout(wait).unwrap() else {
        panic!("note edit")
    };
    assert_eq!(updated.text.as_deref(), Some("Friday"));
    assert_eq!(updated.people[1].caret, Some(6));
    let start = Instant::now();
    drop(ben);
    let Event::Frame(left) = host.recv_timeout(PROMPT).unwrap() else {
        panic!("departure")
    };
    assert_eq!(left.people.len(), 1);
    assert_eq!(left.people[0].name, "Anna");
    eprintln!("Guest left in {:?}", start.elapsed());

    let (_cam, guest, joined) = join("Cam");
    assert_eq!(joined.text.as_deref(), Some("Friday"));
    let start = Instant::now();
    let done = owner.stop();
    done.recv_timeout(PROMPT).expect("host cleanup");
    assert!(matches!(host.try_recv(), Ok(Event::Ended)));
    assert!(matches!(guest.recv_timeout(PROMPT), Ok(Event::Ended)));
    eprintln!("Host ended the note in {:?}", start.elapsed());
}

#[test]
fn cancelling_discovery_does_not_wait_for_blocking_work() {
    use std::sync::mpsc;
    let (started, ready) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let (send, events) = mpsc::channel();
    let session = Session::spawn(
        "Anna".into(),
        move |event| send.send(event).unwrap(),
        async move {
            tokio::task::spawn_blocking(move || {
                started.send(()).unwrap();
                let _ = wait.recv_timeout(Duration::from_secs(10));
            })
            .await
            .unwrap();
            Err(Error::Closed)
        },
    )
    .unwrap();
    ready.recv_timeout(Duration::from_secs(3)).unwrap();
    drop(session);
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(3)),
        Ok(Event::Ended)
    ));
    release.send(()).unwrap();
}

#[tokio::test(start_paused = true)]
async fn opening_has_an_overall_deadline() {
    let (_commands, rx) = mpsc::channel(1);
    let (_stop, stopped) = tokio::sync::oneshot::channel();
    let start = tokio::time::Instant::now();
    timeout(
        OPEN_TIMEOUT + DEADLINE,
        run_session(
            "Anna".into(),
            rx,
            stopped,
            &|_| panic!("never connected"),
            std::future::pending(),
        ),
    )
    .await
    .unwrap();
    assert_eq!(start.elapsed(), OPEN_TIMEOUT);
}

#[tokio::test(start_paused = true)]
async fn only_the_first_frame_has_a_deadline() {
    let (_commands, rx) = mpsc::channel(1);
    let (mut io, _silent) = tokio::io::duplex(4096);
    let stalled = guest(&mut io, Channel::Note, "Ben".into(), rx, &|_| {
        panic!("unexpected frame")
    });
    assert!(matches!(
        timeout(DEADLINE * 2, stalled).await,
        Ok(Err(Error::Timeout))
    ));

    let (mut io, mut host) = tokio::io::duplex(4096);
    let mut room = Room::default();
    room.enter(0, "Anna".into()).unwrap();
    room.enter(1, "Ben".into()).unwrap();
    let (send, mut frames) = mpsc::channel(1);
    let (_commands, rx) = mpsc::channel(1);
    let notify = |event| send.try_send(event).unwrap();
    let client = guest(&mut io, Channel::Note, "Ben".into(), rx, &notify);
    let exchange = async {
        assert_eq!(read::<String>(&mut host).await.unwrap(), "Ben");
        write(&mut host, &room.frame(1, true, None)).await.unwrap();
        assert!(matches!(frames.recv().await, Some(Event::Frame(_))));
        tokio::time::advance(DEADLINE * 2).await;
        write(&mut host, &room.frame(1, false, None)).await.unwrap();
        assert!(matches!(frames.recv().await, Some(Event::Frame(_))));
    };
    tokio::select! {
        result = client => panic!("idle client disconnected: {result:?}"),
        result = timeout(DEADLINE * 3, exchange) => result.unwrap(),
    }
}

#[tokio::test]
async fn cancellation_during_registration_removes_the_pending_key() {
    let relay = LocalRelay::new();
    let server = relay.server().await;
    let route = server.route;
    let key = client::public(&signing_key().unwrap());
    // Submit a real registration but never consume the acknowledgement.
    {
        let mut pending = std::pin::pin!(server.register(key));
        std::future::poll_fn(|cx| {
            assert!(pending.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        timeout(DEADLINE, async {
            while !relay.hub.names_dial_key(route, &key) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }
    server.finish().await.unwrap();
    assert!(!relay.hub.names_dial_key(route, &key));
}

#[tokio::test]
async fn lost_relay_and_stalled_shutdown_do_not_report_confirmation() {
    let relay = LocalRelay::new();
    let connection = client::connect(relay.addr, relay.config.pin).await.unwrap();
    let server = Server::start(relay.config.endpoint.clone(), connection.clone())
        .await
        .unwrap();
    connection.close(0u32.into(), b"closing");
    timeout(DEADLINE, server.closed()).await.unwrap();
    assert_eq!(
        server.finish().await,
        Err(RevocationError::RelayUnavailable)
    );

    let server = relay.server().await;
    // A registration still held by a stalled task keeps the dispatcher alive.
    let (_mailbox, _slot) = server
        .register(client::public(&signing_key().unwrap()))
        .await
        .unwrap();
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    let result = timeout(DEADLINE * 2, server.finish()).await.unwrap();
    assert_eq!(result, Err(RevocationError::TimedOut));
    assert!(start.elapsed() >= DEADLINE);
}

// The relay runs on this test's current thread. Once the invite is live,
// park it so the host cannot receive an acknowledgement for the empty list.
#[tokio::test]
async fn unanswered_revocation_reports_timeout_before_session_ends() {
    let relay = LocalRelay::new();
    let addr = relay.addr;
    let pin = relay.config.pin;
    let endpoint = relay.config.endpoint.clone();
    let (invited, mut invitations) = mpsc::channel(1);
    let (send, events) = std::sync::mpsc::channel();
    let session = Session::spawn(
        "Anna".into(),
        move |event| match event {
            Event::Frame(_) => {},
            Event::Invitation(invitation) => invited
                .try_send((invitation, tokio::runtime::Handle::current()))
                .unwrap(),
            other => send.send(other).unwrap(),
        },
        async move {
            let conn = client::connect(addr, pin).await?;
            Server::start(endpoint, conn).await.map(Connection::Host)
        },
    )
    .unwrap();
    session.send(Command::Invite).unwrap();
    let (invitation, host) = timeout(DEADLINE, invitations.recv())
        .await
        .unwrap()
        .unwrap();
    let trusted = std::slice::from_ref(&relay.config);
    let (offer, _) = Offer::decode_for(invitation.link.expose_secret(), trusted, PREFIX).unwrap();
    assert!(invitation.finish(true));
    let key = client::public(&offer.dial);
    assert!(relay.hub.names_dial_key(offer.route, &key));

    // Advance only the panel's private runtime. A synchronous receive keeps
    // the relay parked and bounds the test even if shutdown hangs.
    host.spawn(async move {
        tokio::time::pause();
        drop(session);
    });
    let wait = Duration::from_secs(3);
    assert!(matches!(
        events.recv_timeout(wait),
        Ok(Event::RevocationFailed(RevocationError::TimedOut))
    ));
    assert!(matches!(events.recv_timeout(wait), Ok(Event::Ended)));
    assert!(relay.hub.names_dial_key(offer.route, &key));
}

#[test]
fn a_truncated_group_invite_is_rejected_before_contacting_the_relay() {
    let (tx, events) = std::sync::mpsc::channel();
    let link = SecretString::from(format!("{}truncated", Channel::Group.prefix()));
    let session = Session::start(Relay::public(), "Cara".into(), Some(link), move |event| {
        tx.send(event).unwrap();
    })
    .unwrap();
    assert!(matches!(
        events.recv_timeout(PROMPT),
        Ok(Event::InvalidInvitation)
    ));
    assert!(matches!(events.recv_timeout(PROMPT), Ok(Event::Ended)));
    assert!(session.ended());
}

#[tokio::test]
async fn a_busy_relay_recovers_without_consuming_the_invite_or_dropping_the_first_guest() {
    use crate::editing::note::group::{Role, Target};
    timeout(Duration::from_secs(10), async {
        let mut options = sheprd_relay::Options::default();
        options.limits.max_sessions_per_route = 2;
        let relay = LocalRelay::with_options(options);
        let mut host = Panel::open(relay.server().await, Channel::Group);
        host.frame().await;
        let (mut ben, _) = host.invite(&relay, "Ben").await;
        host.frame().await;
        assert_eq!(ben.frame().await.me, 1);

        // Hold the last slot open before the authenticated hello. Release it
        // only once the relay has actually refused Cara's next dial.
        let offer = host.offer(&relay.config).await;
        let conn = client::connect(relay.addr, relay.config.pin).await.unwrap();
        let held = client::dial(&conn, offer.route, &offer.dial).await.unwrap();
        ben.input(Input::Post {
            to: Target::Everyone,
            text: "Still here".into(),
        })
        .await;
        assert_eq!(ben.frame().await.posted, Some(true));
        assert_eq!(host.frame().await.people.len(), 2);

        let busy = || {
            relay
                .hub
                .metrics
                .totals()
                .dials
                .into_iter()
                .find_map(|(k, n)| (k == "busy").then_some(n))
                .unwrap_or(0)
        };
        let release = async {
            while busy() == 0 {
                tokio::task::yield_now().await;
            }
            drop(held);
        };
        let ((mut cara, _), ()) =
            tokio::join!(Panel::join(&relay, Channel::Group, offer, "Cara"), release);
        for (panel, id) in [(&mut host, 0), (&mut ben, 1), (&mut cara, 2)] {
            let frame = panel.frame().await;
            assert_eq!(frame.me, id);
            assert_eq!(frame.people.len(), 3);
            assert_eq!(frame.people[2].role, Some(Role::Chat));
            let history = frame.messages.unwrap();
            let message = history.messages().next().unwrap();
            assert_eq!(message.author, 1);
            assert_eq!(message.text, "Still here");
        }
        // With both slots occupied, stop after the initial dial and two retries.
        let before = busy();
        let extra = host.offer(&relay.config).await;
        assert!(matches!(
            dial(extra, &conn, Channel::Group).await,
            Err(Error::Relay(client::Error::Refused(
                sheprd_relay::wire::Status::Busy
            )))
        ));
        assert_eq!(busy() - before, 3);
        drop(host.commands);
        assert!(host.task.await.unwrap().is_err());
        assert!(ben.task.await.unwrap().is_err());
        assert!(cara.task.await.unwrap().is_err());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn group_permissions_follow_the_connection_and_removed_keys_are_revoked() {
    use crate::editing::note::group::{Delivery, Manage, Role, Target};
    timeout(Duration::from_secs(10), async {
        let relay = LocalRelay::new();
        let server = relay.server().await;
        let route = server.route;
        let mut host = Panel::open(server, Channel::Group);
        let first = host.frame().await;
        assert!(!Channel::Note.accepts(&first));
        let (mut guest, key) = host.invite(&relay, "Anna").await;
        assert_eq!(host.frame().await.people[1].role, Some(Role::Chat));
        assert_eq!(guest.frame().await.me, 1);
        let post = |to| Input::Post {
            to,
            text: "Who is here?".into(),
        };
        let role = |role| Command::Manage(Manage::SetRole { person: 1, role });
        guest.commands.send(role(Role::Ask)).await.unwrap();
        guest.input(post(Target::Agent)).await;
        assert_eq!(guest.frame().await.posted, Some(false));
        guest.input(post(Target::Everyone)).await;
        assert_eq!(guest.frame().await.posted, Some(true));
        let history = host.frame().await.messages.unwrap();
        assert_eq!(history.messages().next().unwrap().author, 1);
        host.commands.send(role(Role::Ask)).await.unwrap();
        host.frame().await;
        assert_eq!(guest.frame().await.people[1].role, Some(Role::Ask));
        guest.input(post(Target::Agent)).await;
        assert_eq!(guest.frame().await.posted, Some(true));
        let history = host.frame().await.messages.unwrap();
        assert_eq!(
            history.messages().next_back().unwrap().delivery,
            Delivery::Pending
        );
        host.commands.send(role(Role::View)).await.unwrap();
        host.frame().await;
        let history = guest.frame().await.messages.unwrap();
        assert_eq!(
            history.messages().next_back().unwrap().delivery,
            Delivery::Declined
        );
        host.commands
            .send(Command::Forward(2, Box::new(|_| panic!("stale approval"))))
            .await
            .unwrap();
        guest.input(post(Target::Everyone)).await;
        assert_eq!(guest.frame().await.posted, Some(false));
        host.commands
            .send(Command::Manage(Manage::Remove { person: 1 }))
            .await
            .unwrap();
        assert_eq!(host.frame().await.people.len(), 1);
        assert!(guest.task.await.unwrap().is_err());
        while relay.hub.names_dial_key(route, &key) {
            tokio::task::yield_now().await;
        }
        let (mut next, _) = host.invite(&relay, "Anna").await;
        assert_eq!(next.frame().await.me, 2);
        assert_eq!(host.frame().await.people[1].role, Some(Role::Chat));
        drop(host.commands);
        assert!(host.task.await.unwrap().is_err());
        assert!(next.task.await.unwrap().is_err());
    })
    .await
    .unwrap();
}

#[test]
fn group_history_is_bounded_and_decisions_are_single_use() {
    use crate::editing::note::group::{Delivery, Role, Target};
    let mut room = Room::group();
    room.enter(0, "Anna".into()).unwrap();
    room.enter(1, "Cam".into()).unwrap();
    assert!(room.role(1, Role::Ask));
    assert!(!room.role(0, Role::View));
    assert!(room.apply(1, edit("", "secret")).is_err());
    assert!(
        serde_json::from_str::<Input>(r#"{"kind":"set_role","person":1,"role":"ask"}"#).is_err()
    );
    assert!(
        serde_json::from_str::<Input>(r#"{"kind":"post","to":"agent","author":0,"text":"hi"}"#)
            .is_err()
    );
    for invalid in [
        "",
        " ",
        "simple://group/v1/share/#redacted",
        &"a".repeat(2049),
    ] {
        assert!(!room.post(1, Target::Agent, invalid.into()));
    }
    assert!(room.post(1, Target::Agent, "hello".into()));
    let history = room.messages.as_mut().unwrap();
    assert!(history.decide(1, Some(Box::new(|m| m.text == "hello" && m.author == 1))));
    assert_eq!(
        history.messages().next().unwrap().delivery,
        Delivery::Submitted
    );
    assert!(!history.decide(1, Some(Box::new(|_| panic!("sent twice")))));
    for _ in 0..40 {
        assert!(room.post(0, Target::Everyone, "Hi".into()));
    }
    assert_eq!(room.messages.as_ref().unwrap().messages().count(), 32);
    for _ in 0..5 {
        assert!(room.post(1, Target::Agent, "a".repeat(2048)));
    }
    assert!(room.leave(1));
    let history = room.messages.unwrap();
    assert_eq!(history.messages().count(), 4);
    assert!(history.messages().all(|m| m.delivery == Delivery::Declined));
}
