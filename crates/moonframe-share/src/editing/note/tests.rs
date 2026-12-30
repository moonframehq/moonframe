//! A real local relay and the same encrypted clients as the desktop.
use {
    crate::{
        Relay,
        editing::{
            Error, Server,
            link::Offer,
            note::{
                Command, Connection, Event, Frame, Input, PREFIX, Reply, Session, dial, guest,
                model::{LIMIT, Room},
                owner,
            },
        },
    },
    secrecy::{ExposeSecret, SecretString},
    sheprd_relay::{Endpoint, client, endpoint::decode_pin},
    std::{net::SocketAddr, time::Duration},
    tokio::{sync::mpsc, time::timeout},
};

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

struct Panel {
    commands: mpsc::Sender<Command>,
    events: mpsc::Receiver<Event>,
    task: tokio::task::JoinHandle<Result<(), Error>>,
}

impl Panel {
    async fn frame(&mut self) -> Frame {
        match self.events.recv().await.unwrap() {
            Event::Frame(f) => f,
            _ => panic!("expected a frame"),
        }
    }

    async fn input(&self, input: Input) {
        self.commands.send(Command::Input(input)).await.unwrap();
    }

    async fn invite(&mut self, relay: &Relay, addr: SocketAddr, name: &'static str) -> Self {
        self.commands.send(Command::Invite).await.unwrap();
        let Event::Invitation(link) = self.events.recv().await.unwrap() else {
            panic!("invite")
        };
        let trusted = std::slice::from_ref(relay);
        assert!(Offer::decode(link.expose_secret(), trusted).is_err());
        let (offer, _) = Offer::decode_for(link.expose_secret(), trusted, PREFIX).unwrap();
        let connection = client::connect(addr, relay.pin).await.unwrap();
        let tunnel = dial(offer, &connection).await.unwrap();
        let (commands, rx) = mpsc::channel(16);
        let (tx, events) = mpsc::channel(16);
        let task = tokio::spawn(async move {
            let mut tunnel = tunnel;
            guest(&mut tunnel.io, name.into(), rx, &|event| {
                tx.try_send(event).unwrap()
            })
            .await
        });
        Self {
            commands,
            events,
            task,
        }
    }
}

#[tokio::test]
async fn encrypted_typing_presence_and_cursors_end_with_the_connection() {
    timeout(Duration::from_secs(12), async {
        let (socket, info) =
            sheprd_relay::bind_quic("127.0.0.1:0".parse().unwrap(), None, None).unwrap();
        let addr = socket.local_addr().unwrap();
        let relay = Relay {
            endpoint: Endpoint::parse("https://example.org").unwrap(),
            pin: decode_pin(&info.pin).unwrap(),
        };
        let (_, hub) = sheprd_relay::app(&sheprd_relay::Options::default(), Some(info)).unwrap();
        let running = tokio::spawn(sheprd_relay::quic::run(socket, hub));
        let connection = client::connect(addr, relay.pin).await.unwrap();
        let server = Server::start(relay.endpoint.clone(), connection)
            .await
            .unwrap();
        let (commands, rx) = mpsc::channel(16);
        let (tx, events) = mpsc::channel(16);
        let task = tokio::spawn(async move {
            owner(&server, "Anna".into(), rx, &|event| {
                tx.try_send(event).unwrap()
            })
            .await
        });
        let mut host = Panel {
            commands,
            events,
            task,
        };
        assert_eq!(host.frame().await.people.len(), 1);
        host.input(edit("", "Ship Friday")).await;
        assert_eq!(host.frame().await.reply, Some(Reply::Applied));
        let mut ben = host.invite(&relay, addr, "Ben").await;
        assert_eq!(host.frame().await.people[1].name, "Ben");
        assert_eq!(ben.frame().await.text.unwrap(), "Ship Friday");
        let mut cam = host.invite(&relay, addr, "Cam").await;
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
        host.task.abort();
        assert!(cam.task.await.unwrap().is_err());
        running.abort();
    })
    .await
    .expect("relay session stalled");
}

// Each panel owns its Tokio runtime, just as on the desktop. Sharing the
// relay's runtime with a panel would keep pumping QUIC after that panel exits.
#[tokio::test]
async fn leaving_and_ending_reach_peers_before_the_idle_timeout() {
    let (socket, info) =
        sheprd_relay::bind_quic("127.0.0.1:0".parse().unwrap(), None, None).unwrap();
    let addr = socket.local_addr().unwrap();
    let pin = decode_pin(&info.pin).unwrap();
    let (_, hub) = sheprd_relay::app(&sheprd_relay::Options::default(), Some(info)).unwrap();
    let running = tokio::spawn(sheprd_relay::quic::run(socket, hub));
    tokio::task::spawn_blocking(move || {
        departures(|name, link, events| {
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
                        let (offer, _) = Offer::decode_for(link.expose_secret(), &trusted, PREFIX)?;
                        dial(offer, &conn).await.map(Connection::Guest)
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
    running.abort();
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
        Session::start(trusted, name.into(), link, move |event| {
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
    let prompt = Duration::from_secs(4);
    let (events, host) = mpsc::channel();
    let owner = start("Anna", None, events);
    assert!(matches!(host.recv_timeout(wait), Ok(Event::Frame(_))));
    let join = |name| {
        owner.send(Command::Invite).unwrap();
        let Event::Invitation(link) = host.recv_timeout(wait).unwrap() else {
            panic!("expected a one-use invitation")
        };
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
    let Event::Frame(left) = host.recv_timeout(prompt).unwrap() else {
        panic!("departure")
    };
    assert_eq!(left.people.len(), 1);
    assert_eq!(left.people[0].name, "Anna");
    eprintln!("Guest left in {:?}", start.elapsed());

    let (_cam, guest, joined) = join("Cam");
    assert_eq!(joined.text.as_deref(), Some("Friday"));
    let start = Instant::now();
    drop(owner);
    assert!(matches!(guest.recv_timeout(prompt), Ok(Event::Ended)));
    eprintln!("Host ended the note in {:?}", start.elapsed());
}
