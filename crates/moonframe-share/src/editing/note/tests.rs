//! A real local relay and the same encrypted clients as the desktop.
use {
    crate::{
        Relay,
        editing::{
            Error, Server,
            link::{Offer, signing_key},
            note::{
                Command, Connection, Event, Frame, HELLO, Input, Invitation, OPEN_TIMEOUT, PREFIX,
                Reply, RevocationError, Session, dial,
                github::Accounts,
                guest,
                model::{LIMIT, MAX_PEOPLE, Room},
                owner, read, run_session, write,
            },
            wire::DEADLINE,
        },
    },
    secrecy::{ExposeSecret, SecretString},
    sheprd_relay::{Endpoint, client, endpoint::decode_pin},
    std::{net::SocketAddr, sync::Arc, time::Duration},
    tokio::{sync::mpsc, time::timeout},
};

mod door;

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
    room.enter(0, "Anna".into(), None).unwrap();
    room.enter(1, "Ben".into(), None).unwrap();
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
    assert!(room.enter(3, "\n".into(), None).is_err());
    assert!(room.leave(1));
    assert!(room.apply(1, edit("", "gone")).is_err());
}

#[test]
fn same_position_follows_host_order_and_cursor_motion_never_changes_text() {
    let mut room = Room::default();
    room.enter(0, "A".into(), None).unwrap();
    room.enter(1, "B".into(), None).unwrap();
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
    hub: Arc<sheprd_relay::hub::Hub>,
    running: tokio::task::JoinHandle<()>,
}

impl LocalRelay {
    fn new() -> Self {
        let (socket, info) =
            sheprd_relay::bind_quic("127.0.0.1:0".parse().unwrap(), None, None).unwrap();
        let addr = socket.local_addr().unwrap();
        let config = Relay {
            endpoint: Endpoint::parse("https://example.org").unwrap(),
            pin: decode_pin(&info.pin).unwrap(),
        };
        let (_, hub) = sheprd_relay::app(&sheprd_relay::Options::default(), Some(info)).unwrap();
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
    commands: mpsc::Sender<Command>,
    events: mpsc::Receiver<Event>,
    task: tokio::task::JoinHandle<Result<(), Error>>,
}

impl Panel {
    fn host(server: Server) -> Self {
        Self::checking(server, None)
    }

    fn checking(server: Server, accounts: Option<Arc<dyn Accounts>>) -> Self {
        let (commands, rx) = mpsc::channel(16);
        let (tx, events) = mpsc::channel(16);
        let task = tokio::spawn(async move {
            let result = owner(&server, "Anna".into(), accounts, rx, &|event| {
                tx.try_send(event).unwrap()
            })
            .await;
            server.finish().await.unwrap();
            result
        });
        Self {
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
        let (offer, _) = Offer::decode_for(link.expose_secret(), trusted, PREFIX).unwrap();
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
        let key = client::public(&offer.dial);
        let connection = client::connect(relay.addr, relay.config.pin).await.unwrap();
        let tunnel = dial(offer, &connection, HELLO).await.unwrap();
        let (commands, rx) = mpsc::channel(16);
        let (tx, events) = mpsc::channel(16);
        let task = tokio::spawn(async move {
            let mut tunnel = tunnel;
            guest(&mut tunnel.io, Some(name.into()), rx, &|event| {
                tx.try_send(event).unwrap()
            })
            .await
        });
        (
            Self {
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
    let relay = LocalRelay::new();
    let addr = relay.addr;
    let pin = relay.config.pin;
    tokio::task::spawn_blocking(move || {
        departures(|name, link, events| {
            Session::spawn(
                name.into(),
                None,
                move |event| {
                    let _ = events.send(event);
                },
                async move {
                    let conn = client::connect(addr, pin).await?;
                    let endpoint = Endpoint::parse("https://example.org").unwrap();
                    if let Some(link) = link {
                        let trusted = [Relay { endpoint, pin }];
                        let (offer, _) = Offer::decode_for(link.expose_secret(), &trusted, PREFIX)?;
                        dial(offer, &conn, HELLO)
                            .await
                            .map(|tunnel| Connection::Guest(tunnel, false))
                    } else {
                        Server::start(endpoint, conn).await.map(Connection::Host)
                    }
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
    departures(|name, link, events| {
        let mut trusted = Relay::public();
        if let Ok(endpoint) = std::env::var("MOONFRAME_TEST_RELAY") {
            trusted.retain(|relay| relay.endpoint.to_string() == endpoint);
            assert!(!trusted.is_empty(), "expected a built-in public relay URL");
        }
        if let Some(link) = &link {
            let (_, relay) = Offer::decode_for(link.expose_secret(), &trusted, PREFIX).unwrap();
            eprintln!("Joining through {}", relay.endpoint);
        }
        Session::start(trusted, name.into(), link, None, move |event| {
            let _ = events.send(event);
        })
        .unwrap()
    });
}

fn departures(
    start: impl Fn(&str, Option<SecretString>, std::sync::mpsc::Sender<Event>) -> Session,
) {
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
        None,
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
            None,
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
    let stalled = guest(&mut io, Some("Ben".into()), rx, &|_| {
        panic!("unexpected frame")
    });
    assert!(matches!(
        timeout(DEADLINE * 2, stalled).await,
        Ok(Err(Error::Timeout))
    ));

    let (mut io, mut host) = tokio::io::duplex(4096);
    let mut room = Room::default();
    room.enter(0, "Anna".into(), None).unwrap();
    room.enter(1, "Ben".into(), None).unwrap();
    let (send, mut frames) = mpsc::channel(1);
    let (_commands, rx) = mpsc::channel(1);
    let notify = |event| send.try_send(event).unwrap();
    let client = guest(&mut io, Some("Ben".into()), rx, &notify);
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
        None,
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
