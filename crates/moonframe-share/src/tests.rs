use {
    crate::{Event, Live, Relay, Session, Source, until_stopped},
    herdr_chat_protocol::{
        Cursor, EndpointId, Entry, EntryId, EntryKind, SessionInfo, Transcript, sharing::Update,
    },
    sheprd_relay::{Endpoint, client, endpoint::decode_pin},
    sheprd_share::{gateway::peer::Peer, link, worker::Owner},
    std::time::Duration,
    tokio::sync::{mpsc, oneshot, watch},
};

#[test]
fn only_an_accepted_notice_opens_the_source() {
    for accepted in [false, true] {
        let (sent, received) = std::sync::mpsc::channel();
        let mut live = Live::start(
            Vec::new(),
            || None,
            move |event| {
                if let Event::Ended(result) = event {
                    sent.send(result).unwrap();
                }
            },
        )
        .unwrap();
        live.acknowledge(accepted);
        // Too late to change what was decided.
        live.interrupt();
        let result = received.recv_timeout(Duration::from_secs(5)).unwrap();
        if accepted {
            assert!(matches!(result, Err(crate::Error::Disconnected)));
        } else {
            assert!(matches!(result, Err(crate::Error::Unconfirmed)));
        }
    }
}

#[test]
fn a_prompt_that_overtakes_setup_says_so() {
    let (sent, received) = std::sync::mpsc::channel();
    let mut live = Live::start(
        Vec::new(),
        || None,
        move |event| {
            if let Event::Ended(result) = event {
                sent.send(result).unwrap();
            }
        },
    )
    .unwrap();
    live.interrupt();
    live.acknowledge(true);
    let result = received.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(result, Err(crate::Error::Interrupted)));
}

/// What a guest sees of a chat shared once `before` entries were there.
fn seen(entries: &[EntryKind], before: usize, running: bool) -> Vec<String> {
    let chat = EndpointId::random();
    let cursor = Cursor::new_epoch();
    let mut transcript = Transcript {
        session: Some(SessionInfo {
            id: "session".into(),
            restored_entries: Default::default(),
            can_steer: false,
            continued: None,
            cwd: None,
            title: None,
        }),
        entries: (1..)
            .zip(entries)
            .map(|(id, kind)| Entry {
                id: EntryId(id),
                kind: kind.clone(),
            })
            .collect(),
        turn: running.then_some(herdr_chat_protocol::Turn {
            started_ms: 1,
            automated: false,
            answered: false,
        }),
        ..Transcript::default()
    };
    let all = std::mem::take(&mut transcript.entries);
    transcript.entries = all[..before].to_vec();
    let source = Source::capture(&chat, cursor, &transcript).unwrap();
    transcript.entries = all;
    let shared = source.collect(&chat, cursor, &transcript).unwrap().finish();
    shared
        .transcript
        .entries
        .iter()
        .filter_map(|entry| match &entry.kind {
            EntryKind::User { text, .. } | EntryKind::Agent { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn asked(text: &str) -> EntryKind {
    EntryKind::User {
        text: text.into(),
        files: 0,
        guest: None,
        note: None,
    }
}

fn answered(text: &str) -> EntryKind {
    EntryKind::Agent { text: text.into() }
}

fn ended() -> EntryKind {
    EntryKind::Turn(herdr_chat_protocol::TurnSummary {
        duration_ms: 1,
        ended_ms: None,
        end: herdr_chat_protocol::TurnEnd::Done,
        patch: None,
        tokens: None,
    })
}

fn delivery() -> EntryKind {
    asked(&moonframe_chat_view::scheduled::prompt(
        "job",
        "Summarize",
        &"secret",
    ))
}

#[test]
fn only_a_new_prompt_ends_the_privacy_of_a_scheduled_turn() {
    let auto = moonframe_chat_view::auto::tell(moonframe_chat_view::auto::Sender::Auto, "go on");
    let entries = [
        delivery(),
        answered("secret"),
        // Steered into the running turn.
        asked("and then?"),
        answered("secret"),
        ended(),
        // A background task woke the agent.
        answered("secret"),
        ended(),
        asked(&auto),
        answered("secret"),
        ended(),
        asked("new subject"),
        answered("public"),
    ];
    assert_eq!(seen(&entries, 1, true), ["new subject", "public"]);
}

#[test]
fn a_delivery_that_never_ended_does_not_hide_the_next_prompt() {
    let entries = [
        delivery(),
        answered("secret"),
        asked("still there?"),
        answered("yes"),
    ];
    assert_eq!(seen(&entries, 2, false), ["still there?", "yes"]);
}

#[test]
fn a_delivery_shown_before_its_turn_is_announced_stays_running() {
    let entries = [
        delivery(),
        // Steered in once the turn had started.
        asked("and then?"),
        answered("secret"),
    ];
    assert!(seen(&entries, 1, false).is_empty());
}

#[test]
fn a_link_started_after_the_prompt_was_cut_hides_the_rest_of_that_turn() {
    let chat = EndpointId::random();
    let cursor = Cursor::new_epoch();
    let said = |id, text: &str| Entry {
        id: EntryId(id),
        kind: EntryKind::Agent { text: text.into() },
    };
    let mut transcript = Transcript {
        session: Some(SessionInfo {
            id: "session".into(),
            restored_entries: Default::default(),
            can_steer: false,
            continued: None,
            cwd: None,
            title: None,
        }),
        truncated: true,
        ..Transcript::default()
    };
    transcript.entries = vec![said(1, "private so far")];
    transcript.turn = Some(herdr_chat_protocol::Turn {
        started_ms: 1,
        automated: false,
        answered: false,
    });
    let source = Source::capture(&chat, cursor, &transcript).unwrap();
    transcript.entries.push(said(2, "still private"));
    let hidden = source.collect(&chat, cursor, &transcript).unwrap().finish();
    assert!(hidden.transcript.entries.is_empty());
    transcript.entries.push(Entry {
        id: EntryId(3),
        kind: EntryKind::Turn(herdr_chat_protocol::TurnSummary {
            duration_ms: 1,
            ended_ms: None,
            end: herdr_chat_protocol::TurnEnd::Done,
            patch: None,
            tokens: None,
        }),
    });
    transcript.entries.push(Entry {
        id: EntryId(4),
        kind: asked("next"),
    });
    transcript.entries.push(said(5, "public"));
    let shown = source.collect(&chat, cursor, &transcript).unwrap().finish();
    assert_eq!(shown.transcript.entries.len(), 2);
    assert_eq!(shown.transcript.entries[0].id, EntryId(4));
}

#[test]
fn relay_requires_secure_transport_and_a_pin() {
    let pin = sheprd_relay::endpoint::encode_pin(&[1; 32]);
    assert!(Relay::pinned("https://example.org", &pin).is_some());
    assert!(Relay::pinned("http://localhost", &pin).is_none());
    assert!(Relay::pinned("https://example.org", "bad").is_none());
}

#[test]
fn public_relays_have_distinct_endpoints_and_pins() {
    let relays = Relay::public();
    assert!(relays.len() >= 2);
    for (i, relay) in relays.iter().enumerate() {
        assert!(relay.endpoint.is_secure() && relay.endpoint.is_public());
        for other in &relays[..i] {
            assert_ne!(relay.endpoint, other.endpoint);
            assert_ne!(relay.pin, other.pin);
        }
    }
}

/// Verify the deployed viewer and QUIC pins without registering any route.
#[tokio::test]
#[ignore = "contacts Sheprd's public relays"]
async fn deployed_public_relays_accept_pinned_connections() {
    for relay in Relay::public() {
        let (endpoint, connection) = crate::connect(vec![relay]).await.unwrap();
        assert!(endpoint.is_public());
        connection.close(0u32.into(), b"");
    }
}

#[tokio::test]
async fn a_live_guest_sees_only_new_public_text_and_loses_access_on_stop() {
    let (socket, info) =
        sheprd_relay::bind_quic("127.0.0.1:0".parse().unwrap(), None, None).unwrap();
    let address = socket.local_addr().unwrap();
    let pin = decode_pin(&info.pin).unwrap();
    let (_, hub) = sheprd_relay::app(&sheprd_relay::Options::default(), Some(info)).unwrap();
    let relay = tokio::spawn(sheprd_relay::quic::run(socket, hub));
    let connection = client::connect(address, pin).await.unwrap();
    let viewer = client::connect(address, pin).await.unwrap();
    let endpoint = Endpoint::parse("https://example.org").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let owner = Owner::open(&dir.path().join("sharing")).unwrap();
    let chat = EndpointId::random();
    let mut cursor = Cursor::new_epoch();
    let mut transcript = Transcript::new("Claude");
    transcript.session = Some(SessionInfo {
        restored_entries: Default::default(),
        can_steer: false,
        id: "private-session".into(),
        cwd: None,
        title: None,
        continued: None,
    });
    transcript.entries.push(Entry {
        id: EntryId(1),
        kind: EntryKind::Agent {
            text: "private history".into(),
        },
    });
    let selection = Source::capture(&chat, cursor, &transcript).unwrap();
    let first = selection
        .collect(&chat, cursor, &transcript)
        .unwrap()
        .finish();
    assert!(first.transcript.entries.is_empty());
    assert!(
        selection
            .collect(&chat, Cursor::new_epoch(), &transcript)
            .is_none()
    );
    assert!(
        selection
            .collect(&EndpointId::random(), cursor, &transcript)
            .is_none()
    );
    // A reply begins after the click but before the gateway starts.
    transcript.entries.push(Entry {
        id: EntryId(2),
        kind: EntryKind::Agent {
            text: "Starting".into(),
        },
    });
    cursor.seq += 1;
    let first = selection
        .collect(&chat, cursor, &transcript)
        .unwrap()
        .finish();
    let (source, feed) = watch::channel(Some(first.clone()));
    let id = crate::create(&owner, feed).await.unwrap();
    let (latest, current) = watch::channel(first);
    let (updates, changed) = mpsc::channel(1);
    let (stop, stopped) = oneshot::channel();
    let live = Live {
        approval: None,
        updates,
        _stop: stop,
    };
    let (links, mut ready) = mpsc::channel(1);
    let host = owner.clone();
    let address = endpoint.clone();
    let serving = tokio::spawn(async move {
        let session = Session {
            owner: &host,
            id,
            endpoint: &address,
            connection,
        };
        let serve = session.serve(
            source,
            changed,
            || Some(current.borrow().clone()),
            |event| {
                if let Event::Ready { link, .. } = event {
                    links.try_send(link.to_owned()).unwrap();
                }
            },
        );
        until_stopped(&host, id, stopped, serve).await
    });
    let link = ready.recv().await.unwrap();
    let (invite, offer) = link::decode(&link, &endpoint, 0).unwrap();
    let mut peer = Peer::connect(&viewer, &offer, id, invite.grant, &invite.capability)
        .await
        .unwrap();
    let Update::Snapshot {
        transcript: before, ..
    } = peer.read(None).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(before.entries.len(), 1);
    assert!(matches!(&before.entries[0].kind, EntryKind::Agent { text } if text == "Starting"));
    transcript.entries[1].kind = EntryKind::Agent {
        text: "Starting here".into(),
    };
    let framed =
        moonframe_chat_view::frame("private app context", "Plan a trip /share/card#private");
    let text = moonframe_chat_view::auto::tell(moonframe_chat_view::auto::Sender::User, &framed);
    transcript.entries.extend([
        Entry {
            id: EntryId(3),
            kind: EntryKind::User {
                text: format!("{text}\n{}private-file", herdr_chat_protocol::ATTACHED),
                files: 1,
                guest: None,
                note: Some("private note".into()),
            },
        },
        Entry {
            id: EntryId(4),
            kind: EntryKind::Thought {
                text: "private reasoning".into(),
            },
        },
        Entry {
            id: EntryId(5),
            kind: EntryKind::Tool(herdr_chat_protocol::Tool {
                call_id: "private-call".into(),
                content: vec![herdr_chat_protocol::ToolContent::Text {
                    text: "private result".into(),
                }],
                kind: herdr_chat_protocol::ToolKind::Execute,
                locations: vec![],
                parent: None,
                started_ms: None,
                status: herdr_chat_protocol::ToolStatus::Completed,
                title: "private tool".into(),
            }),
        },
        Entry {
            id: EntryId(6),
            kind: EntryKind::User {
                text: moonframe_chat_view::auto::tell(
                    moonframe_chat_view::auto::Sender::Auto,
                    "auto only",
                ),
                files: 0,
                guest: None,
                note: None,
            },
        },
        Entry {
            id: EntryId(7),
            kind: EntryKind::User {
                text: "guest only".into(),
                files: 0,
                guest: Some(herdr_chat_protocol::Guest::new("Ada", "web")),
                note: None,
            },
        },
        Entry {
            id: EntryId(8),
            kind: EntryKind::User {
                text: moonframe_chat_view::scheduled::prompt(
                    "job-1",
                    "Summarize the report",
                    &"private result",
                ),
                files: 0,
                guest: None,
                note: None,
            },
        },
        Entry {
            id: EntryId(9),
            kind: EntryKind::Agent {
                text: "The private report says ...".into(),
            },
        },
        Entry {
            id: EntryId(10),
            kind: EntryKind::Turn(herdr_chat_protocol::TurnSummary {
                duration_ms: 1,
                ended_ms: None,
                end: herdr_chat_protocol::TurnEnd::Done,
                patch: None,
                tokens: None,
            }),
        },
        Entry {
            id: EntryId(11),
            kind: asked("Where next?"),
        },
        Entry {
            id: EntryId(12),
            kind: EntryKind::Agent {
                text:
                    "Visit Lisbon\n~~~sheprd-luau\nreturn 1\n~~~\nhttps://relay.test/share/#secret"
                        .into(),
            },
        },
    ]);
    // The owner might also open a new link while the scheduled task runs.
    let mut during = transcript.clone();
    during.entries.retain(|entry| entry.id <= EntryId(8));
    let midway = Source::capture(&chat, cursor, &during).unwrap();
    cursor.seq += 1;
    let visible = midway.collect(&chat, cursor, &transcript).unwrap().finish();
    assert_eq!(visible.transcript.entries.len(), 2);
    assert_eq!(visible.transcript.entries[0].id, EntryId(11));
    // Even if the prompt itself has since fallen out of the transcript.
    during.entries = transcript
        .entries
        .iter()
        .filter(|e| e.id >= EntryId(9))
        .cloned()
        .collect();
    during.truncated = true;
    let trimmed = selection.collect(&chat, cursor, &during).unwrap().finish();
    assert_eq!(trimmed.transcript.entries, visible.transcript.entries);
    let next = selection
        .collect(&chat, cursor, &transcript)
        .unwrap()
        .finish();
    transcript.session.as_mut().unwrap().id = "replacement".into();
    assert!(selection.collect(&chat, cursor, &transcript).is_none());
    latest.send_replace(next);
    live.changed();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let Update::Snapshot { transcript: shown, .. } = peer.read(None).await.unwrap() else { panic!() };
            if shown.entries == before.entries { continue; }
            assert!(shown.read_only);
            assert!(shown.session.is_none());
            assert_eq!(shown.entries.len(), 4);
            assert!(matches!(&shown.entries[0].kind, EntryKind::Agent { text } if text == "Starting here"));
            assert!(matches!(&shown.entries[1].kind, EntryKind::User { text, files: 0, note: None, .. } if text == "Plan a trip /share/[redacted]"));
            assert!(matches!(&shown.entries[3].kind, EntryKind::Agent { text } if text == "Visit Lisbon\n~~~luau\nreturn 1\n~~~\nhttps://relay.test/share/[redacted]"));
            break;
        }
    }).await.unwrap();
    drop(live);
    tokio::time::timeout(Duration::from_secs(5), serving)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(5), peer.read(None))
            .await
            .unwrap()
            .is_err()
    );
    assert!(
        Peer::connect(&viewer, &offer, id, invite.grant, &invite.capability)
            .await
            .is_err()
    );
    relay.abort();
}
