//! Run the same three-person group scenario with separate desktop session
//! runtimes on the local relay and, by explicit request, a public relay.
use {
    crate::{
        Relay,
        editing::note::{
            Channel, Command, Event, Input, Session,
            group::{Manage, Role, Target},
            tests::{StartRoom, local_room},
        },
    },
    std::{sync::mpsc, time::Duration},
};

#[tokio::test]
async fn three_participants_share_history_and_permissions_over_a_local_relay() {
    local_room(Channel::Group, discussion).await;
}

#[test]
#[ignore = "exchanges synthetic group messages through a public Sheprd relay"]
fn public_group_chat() {
    discussion(&|name, link, tx| {
        let mut trusted = Relay::public();
        if let Ok(address) = std::env::var("MOONFRAME_TEST_RELAY") {
            trusted.retain(|relay| relay.endpoint.to_string() == address);
            assert!(!trusted.is_empty(), "expected a built-in public relay URL");
        }
        let notify = move |event| {
            let _ = tx.send(event);
        };
        match link {
            Some(link) => Session::start(trusted, name.into(), Some(link), notify),
            None => Session::group(trusted, name.into(), notify),
        }
        .unwrap()
    });
}

fn discussion(start: StartRoom<'_>) {
    let wait = Duration::from_secs(35);
    let frame = |events: &mpsc::Receiver<Event>| match events.recv_timeout(wait).unwrap() {
        Event::Frame(frame) => frame,
        Event::RelayFull => panic!("relay at capacity"),
        Event::InvalidInvitation => panic!("invalid invitation"),
        _ => panic!("room ended before the expected frame"),
    };
    let (tx, host) = mpsc::channel();
    let owner = start("Host", None, tx);
    assert_eq!(frame(&host).me, 0);
    let join = |name: &str| {
        owner.send(Command::Invite).unwrap();
        let Event::Invitation(invite) = host.recv_timeout(wait).unwrap() else {
            panic!("missing invite")
        };
        let link = invite.link.clone();
        assert!(invite.finish(true));
        let (tx, guest) = mpsc::channel();
        let peer = start(name, Some(link), tx);
        (peer, guest)
    };
    let (peer, guest) = join("Ben");
    let id = frame(&guest).me;
    assert_eq!(frame(&host).people.len(), 2);
    peer.send(Command::Input(Input::Post {
        to: Target::Everyone,
        text: "Group test".into(),
    }))
    .unwrap();
    assert_eq!(frame(&guest).posted, Some(true));
    let history = frame(&host).messages.unwrap();
    assert_eq!(history.messages().next().unwrap().text, "Group test");
    let (second, cara) = join("Cara");
    // Observe an admission refusal before waiting for a roster that would never arrive.
    for events in [&cara, &host, &guest] {
        let joined = frame(events);
        assert_eq!(joined.people.len(), 3);
        assert_eq!(joined.people[2].name, "Cara");
        assert_eq!(joined.messages.unwrap().messages().count(), 1);
    }
    owner
        .send(Command::Manage(Manage::SetRole {
            person: id,
            role: Role::View,
        }))
        .unwrap();
    for events in [&host, &guest, &cara] {
        assert_eq!(frame(events).people[1].role, Some(Role::View));
    }
    peer.send(Command::Input(Input::Post {
        to: Target::Everyone,
        text: "Refused".into(),
    }))
    .unwrap();
    assert_eq!(frame(&guest).posted, Some(false));
    owner
        .send(Command::Manage(Manage::Remove { person: id }))
        .unwrap();
    assert!(matches!(guest.recv_timeout(wait), Ok(Event::Ended)));
    for events in [&host, &cara] {
        assert_eq!(frame(events).people.len(), 2);
    }
    second
        .send(Command::Input(Input::Post {
            to: Target::Everyone,
            text: "Still connected".into(),
        }))
        .unwrap();
    assert_eq!(frame(&cara).posted, Some(true));
    let history = frame(&host).messages.unwrap();
    let last = history.messages().next_back().unwrap();
    assert_eq!(last.author, 2);
    assert_eq!(last.text, "Still connected");
    owner.stop().recv_timeout(wait).unwrap();
    assert!(matches!(cara.recv_timeout(wait), Ok(Event::Ended)));
}
