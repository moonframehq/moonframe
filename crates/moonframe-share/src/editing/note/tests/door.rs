//! Who gets past the door, over a real local relay, with GitHub played here.
use {
    crate::editing::{
        Error,
        link::Offer,
        note::{
            Ask, CHECKED_HELLO, CHECKED_PREFIX, Command, Door, Event, PREFIX, dial, door,
            github::{Account, Accounts, Code, Poll, Problem},
            guest,
            tests::{LocalRelay, Panel, edit},
        },
    },
    secrecy::{ExposeSecret, SecretString},
    sheprd_relay::client,
    std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
        time::Duration,
    },
    tokio::{sync::mpsc, time::timeout},
};

fn account(id: u64, login: &str) -> Account {
    Account {
        id,
        login: login.into(),
        name: login.to_uppercase(),
    }
}

/// Each sign-in ends as the next of these.
struct Played(Mutex<VecDeque<Result<Account, Problem>>>);

impl Accounts for Played {
    fn find(&self, login: &str) -> Result<Account, Problem> {
        match login {
            "maya" => Ok(account(7, "maya")),
            _ => Err(Problem::Unknown),
        }
    }

    fn start(&self) -> Result<Code, Problem> {
        Ok(Code {
            device: SecretString::from("device".to_owned()),
            user: "WDJB-MJHT".into(),
            interval: Duration::from_millis(1),
            lifetime: Duration::from_secs(60),
        })
    }

    fn poll(&self, _: &SecretString) -> Result<Poll, Problem> {
        match self.0.lock().unwrap().pop_front() {
            Some(result) => result.map(Poll::Done),
            None => Ok(Poll::Wait(false)),
        }
    }
}

async fn hosting(
    relay: &LocalRelay,
    sign_ins: impl IntoIterator<Item = Result<Account, Problem>>,
) -> Panel {
    let played = Played(Mutex::new(sign_ins.into_iter().collect()));
    let mut host = Panel::checking(relay.server().await, Some(Arc::new(played)));
    host.frame().await;
    host.input(edit("", "secret plans")).await;
    host.frame().await;
    host
}

/// Opens the next invitation, as someone who got hold of it.
async fn arrive(relay: &LocalRelay, host: &mut Panel, invite: Command) -> Panel {
    host.commands.send(invite).await.unwrap();
    let Event::Invitation(invitation) = host.events.recv().await.unwrap() else {
        panic!("no invitation")
    };
    let trusted = std::slice::from_ref(&relay.config);
    let link = invitation.link.clone();
    assert!(Offer::decode_for(link.expose_secret(), trusted, PREFIX).is_err());
    let (offer, _) = Offer::decode_for(link.expose_secret(), trusted, CHECKED_PREFIX).unwrap();
    assert!(invitation.finish(true));
    let connection = client::connect(relay.addr, relay.config.pin).await.unwrap();
    let mut tunnel = dial(offer, &connection, CHECKED_HELLO).await.unwrap();
    let (commands, mut rx) = mpsc::channel(16);
    let (tx, events) = mpsc::channel(16);
    let task = tokio::spawn(async move {
        let _connection = connection;
        let notify = |event| tx.try_send(event).unwrap();
        door::guest(&mut tunnel.io, &mut rx, &notify).await?;
        guest(&mut tunnel.io, None, rx, &notify).await
    });
    Panel {
        commands,
        events,
        task,
    }
}

async fn told(panel: &mut Panel) -> Door {
    match panel.events.recv().await {
        Some(Event::Door(door)) => door,
        Some(Event::Frame(frame)) => panic!("in the note: {frame:?}"),
        _ => panic!("expected the door"),
    }
}

async fn ask(panel: &Panel, ask: Ask) {
    panel.commands.send(Command::Door(ask)).await.unwrap();
}

async fn sign_in(panel: &mut Panel) -> Door {
    ask(panel, Ask::SignIn).await;
    assert_eq!(told(panel).await, Door::Code {
        code: "WDJB-MJHT".into()
    });
    told(panel).await
}

fn for_maya() -> Command {
    Command::InviteAccount("maya".into())
}

async fn within(test: impl Future<Output = ()>) {
    timeout(Duration::from_secs(20), test)
        .await
        .expect("the door stalled");
}

#[tokio::test]
async fn the_invited_account_gets_in_even_after_its_login_changed() {
    within(async {
        let relay = LocalRelay::new();
        let mut host = hosting(&relay, [Err(Problem::Declined), Ok(account(7, "maya-new"))]).await;
        let mut maya = arrive(&relay, &mut host, for_maya()).await;
        assert_eq!(told(&mut maya).await, Door::Welcome {
            host: "Anna".into(),
            account: Some("maya".into()),
        });
        let declined = Door::Failed {
            why: Problem::Declined,
        };
        assert_eq!(sign_in(&mut maya).await, declined);
        assert_eq!(sign_in(&mut maya).await, Door::Open);
        let frame = maya.frame().await;
        assert_eq!(frame.text.as_deref(), Some("secret plans"));
        assert_eq!(frame.people[1].login.as_deref(), Some("maya-new"));
        assert_eq!(frame.people[0].login, None);
        assert_eq!(host.frame().await.people[1].name, "MAYA-NEW");
    })
    .await;
}

// The login matches but the account does not: a name someone else took over.
#[tokio::test]
async fn another_account_sees_nothing_until_the_host_says_yes() {
    within(async {
        let relay = LocalRelay::new();
        let mut host = hosting(&relay, [Ok(account(8, "maya")), Ok(account(9, "sam"))]).await;
        for (id, login, allow) in [(1, "maya", false), (2, "sam", true)] {
            let mut guest = arrive(&relay, &mut host, for_maya()).await;
            told(&mut guest).await;
            assert_eq!(sign_in(&mut guest).await, Door::Wrong {
                login: login.into()
            });
            ask(&guest, Ask::Knock).await;
            assert_eq!(told(&mut guest).await, Door::Asking);
            let Some(Event::Knock {
                id: knocked,
                login: shown,
                invited,
                ..
            }) = host.events.recv().await
            else {
                panic!("the host heard nothing")
            };
            assert_eq!(
                (knocked, shown.as_str(), invited.as_str()),
                (id, login, "maya")
            );
            host.commands.send(Command::Admit(id, allow)).await.unwrap();
            assert!(matches!(host.events.recv().await, Some(Event::KnockEnded(n)) if n == id));
            if allow {
                assert_eq!(told(&mut guest).await, Door::Open);
                assert_eq!(guest.frame().await.text.as_deref(), Some("secret plans"));
                assert_eq!(host.frame().await.people.len(), 2);
            } else {
                assert_eq!(told(&mut guest).await, Door::Refused);
                assert!(guest.task.await.unwrap().is_err());
                assert!(guest.events.recv().await.is_none());
            }
        }
    })
    .await;
}

#[tokio::test]
async fn an_account_invitation_takes_no_typed_name_nor_an_early_knock() {
    within(async {
        let relay = LocalRelay::new();
        let mut host = hosting(&relay, []).await;
        for forged in [Ask::Name("Maya".into()), Ask::Knock] {
            let mut guest = arrive(&relay, &mut host, for_maya()).await;
            told(&mut guest).await;
            ask(&guest, forged).await;
            assert!(guest.task.await.unwrap().is_err());
            assert!(guest.events.recv().await.is_none());
        }
        // Nobody was ever shown to the host as present or waiting.
        assert!(host.events.try_recv().is_err());
    })
    .await;
}

#[tokio::test]
async fn an_open_invitation_takes_a_name_or_an_account_and_only_one_is_marked() {
    within(async {
        let relay = LocalRelay::new();
        let mut host = hosting(&relay, [Ok(account(9, "sam"))]).await;
        let mut leo = arrive(&relay, &mut host, Command::Invite).await;
        assert!(matches!(told(&mut leo).await, Door::Welcome {
            account: None,
            ..
        }));
        ask(&leo, Ask::Name("Leo".into())).await;
        assert_eq!(told(&mut leo).await, Door::Open);
        assert_eq!(leo.frame().await.people[1].login, None);
        host.frame().await;
        let mut sam = arrive(&relay, &mut host, Command::Invite).await;
        told(&mut sam).await;
        assert_eq!(sign_in(&mut sam).await, Door::Open);
        let people = sam.frame().await.people;
        assert_eq!(people[1].login, None);
        assert_eq!(people[2].login.as_deref(), Some("sam"));
        host.frame().await;

        // Removing someone takes them out for everyone and cuts them off.
        host.commands.send(Command::Remove(1)).await.unwrap();
        assert_eq!(host.frame().await.people.len(), 2);
        assert!(leo.task.await.unwrap().is_err());
        host.commands.send(Command::Remove(0)).await.unwrap();
        host.input(edit("secret plans", "secret plans!")).await;
        assert_eq!(host.frame().await.people.len(), 2);
    })
    .await;
}

#[tokio::test]
async fn leaving_while_waiting_takes_the_request_back() {
    within(async {
        let relay = LocalRelay::new();
        let mut host = hosting(&relay, [Ok(account(8, "sam"))]).await;
        let mut guest = arrive(&relay, &mut host, for_maya()).await;
        told(&mut guest).await;
        sign_in(&mut guest).await;
        ask(&guest, Ask::Knock).await;
        told(&mut guest).await;
        assert!(matches!(
            host.events.recv().await,
            Some(Event::Knock { .. })
        ));
        guest.task.abort();
        assert!(matches!(
            host.events.recv().await,
            Some(Event::KnockEnded(1))
        ));
        // Too late to let in.
        host.commands.send(Command::Admit(1, true)).await.unwrap();
        host.commands
            .send(Command::InviteAccount("nobody".into()))
            .await
            .unwrap();
        assert!(matches!(
            host.events.recv().await,
            Some(Event::NoAccount(Problem::Unknown))
        ));
    })
    .await;
}

#[tokio::test]
async fn a_host_cannot_put_its_own_words_in_the_sign_in() {
    use crate::editing::note::write;
    for forged in [
        Door::Code {
            code: "go to evil.example".into(),
        },
        Door::Wrong {
            login: "a b".into(),
        },
    ] {
        let (mut io, mut host) = tokio::io::duplex(4096);
        let (_commands, mut rx) = mpsc::channel(1);
        let welcome = Door::Welcome {
            host: "Anna".into(),
            account: None,
        };
        write(&mut host, &welcome).await.unwrap();
        write(&mut host, &forged).await.unwrap();
        let shown = std::cell::Cell::new(0);
        let result = door::guest(&mut io, &mut rx, &|_| shown.set(shown.get() + 1)).await;
        assert!(matches!(result, Err(Error::Protocol)));
        assert_eq!(shown.get(), 1);
    }
}
