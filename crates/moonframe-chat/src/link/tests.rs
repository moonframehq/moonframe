mod lumen;

use {
    super::*,
    crate::{Chat, State},
    herdr_chat_protocol::{Change, Cursor, Entry, EntryId, EntryKind, Transcript},
    moonframe_core::Data,
    std::sync::{Arc, Mutex},
};

#[test]
fn cursor_reconnect_becomes_live_without_a_snapshot() {
    let cursor = Cursor::new_epoch();
    let shared = Arc::new(Mutex::new(State::default()));
    lock(&shared).chats.push(Chat {
        id: "test".into(),
        owner: "chat".into(),
        agent: "test".into(),
        cwd: "/".into(),
        created: 0,
        pid: None,
        signing_birth: None,
        endpoint: None,
        session: None,
        thread_id: None,
        phase: Phase::Reconnecting,
        context: None,
        fresh: false,
        unbriefed: false,
        validation: None,
        settings: None,
        given: Vec::new(),
        sheprds: false,
        transcript: Some(Transcript::new("test")),
        output_revisions: crate::output::Revisions::default(),
        opened: crate::subagents::Opened::default(),
        cursor: Some(cursor),
        writer: None,
        held: Vec::new(),
        closing: false,
        favorite: false,
        quiet: None,
        folder: None,
        host: None,
        past: history::Past::default(),
        ran: Default::default(),
    });
    let host = Handle::new("chat", Path::new("."), Data::Nil, Arc::new(|_| {}));
    let (stream, (mut heard, mut server)) = connection::pair();
    let client_state = Arc::clone(&shared);
    let client = thread::spawn(move || session(&client_state, &host, "test", stream));
    assert!(
        matches!(read_frame::<_, ClientMessage>(&mut heard).unwrap(), Some(ClientMessage::Hello { since: Some(since), .. }) if since == cursor)
    );
    write_frame(&mut server, &ServerMessage::Welcome {
        agent: "test".into(),
        pane: None,
        version: VERSION,
    })
    .unwrap();
    write_frame(&mut server, &ServerMessage::Change {
        cursor: Cursor { seq: 1, ..cursor },
        change: Change::Push {
            entry: Entry {
                id: EntryId(1),
                kind: EntryKind::Agent {
                    text: "replayed".into(),
                },
            },
        },
    })
    .unwrap();
    drop((heard, server));
    assert!(!client.join().unwrap());
    let state = lock(&shared);
    let chat = state.chat("test").unwrap();
    assert_eq!(chat.phase, Phase::Live);
    assert_eq!(chat.cursor.unwrap().seq, 1);
    assert_eq!(
        chat.transcript.as_ref().unwrap().entries[0].kind.text(),
        Some("replayed")
    );
}

fn chat(id: &str, writer: Option<Line>) -> Chat {
    Chat {
        id: id.into(),
        owner: "chat".into(),
        agent: "test".into(),
        cwd: "/".into(),
        created: 0,
        pid: None,
        signing_birth: None,
        endpoint: None,
        session: None,
        thread_id: None,
        phase: Phase::Live,
        context: None,
        fresh: false,
        unbriefed: false,
        validation: None,
        settings: None,
        given: Vec::new(),
        sheprds: false,
        transcript: Some(Transcript::new("test")),
        output_revisions: crate::output::Revisions::default(),
        opened: crate::subagents::Opened::default(),
        cursor: None,
        writer,
        held: Vec::new(),
        closing: false,
        favorite: false,
        quiet: None,
        folder: None,
        host: None,
        past: history::Past::default(),
        ran: Default::default(),
    }
}

#[test]
fn commands_a_chat_never_answered_are_answered_when_it_goes() {
    let seen: Arc<Mutex<Vec<moonframe_providers::Event>>> = Arc::default();
    let events: moonframe_providers::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let host = Handle::new("chat", Path::new("."), Data::Nil, events);
    let mut state = State::default();
    for (chat, reply) in [("a", "first"), ("b", "other")] {
        state.pending.insert(CommandId::random(), crate::Pending {
            chat: chat.into(),
            to: "chat".into(),
            reply: json!(reply),
            action: "prompt",
        });
    }
    state.settle(&host, "a", "the chat disconnected before answering");
    assert_eq!(
        state.pending.len(),
        1,
        "only the gone chat's commands settle"
    );
    let answers: Vec<serde_json::Value> = seen
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            moonframe_providers::Event::Sent { msg, .. } => Some(moonframe_providers::to_json(msg)),
            _ => None,
        })
        .collect();
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0]["reply"], "first");
    assert_eq!(answers[0]["ok"], false);
}

#[test]
fn dropping_the_provider_ends_its_connections_not_its_chats() {
    let ((_, writer), (mut program, _)) = connection::pair();
    let chats = crate::Chats::default();
    let shared = Arc::clone(&chats.state);
    lock(&shared).chats.push(chat("kept", Some(writer)));
    drop(chats);
    {
        let state = lock(&shared);
        assert!(state.detached);
        assert!(
            state.chat("kept").is_some(),
            "the chat itself is not closed"
        );
    }
    // Its connection thread sees it and ends.
    assert!(closing(&shared, "kept"));
    // The connection is shut: the program's side reads its end.
    let mut byte = [0; 1];
    assert_eq!(Read::read(&mut program, &mut byte).unwrap(), 0);
}

#[test]
fn a_prompt_asks_for_suggestions_and_stays_one_the_protocol_reads() {
    for suggests in [true, false] {
        let ((_, mut client), (mut server, _)) = connection::pair();
        let prompt = crate::commands::typed("Go".to_owned(), Vec::new());
        assert!(command(
            &mut client,
            CommandId::random(),
            prompt.clone(),
            suggests
        ));
        let sent = read_frame::<_, serde_json::Value>(&mut server)
            .unwrap()
            .unwrap();
        let asked = sent.pointer("/command/origin/suggests");
        assert_eq!(asked, suggests.then_some(&json!(true)));
        let mut expected = prompt.clone();
        if let Command::Prompt {
            origin: Some(origin),
            ..
        } = &mut expected
        {
            origin.suggests = suggests;
        }
        assert!(matches!(
            serde_json::from_value(sent).unwrap(),
            ClientMessage::Command { command, .. } if command == expected
        ));
    }
}

#[test]
fn permission_denied_on_connect_ends_chat_without_retrying() {
    let shared = Arc::new(Mutex::new(State::default()));
    lock(&shared).chats.push(chat("rebound", None));
    let host = Handle::new("chat", Path::new("."), Data::Nil, Arc::new(|_| {}));
    let mut attempts = 0;
    run_with(
        &shared,
        &host,
        "rebound",
        Path::new("pipe"),
        |_| {
            attempts += 1;
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        },
        // Even if another user's pipe still listens at that name, never probe again.
        |_| true,
    );
    assert_eq!(attempts, 1);
    let state = lock(&shared);
    assert!(matches!(
        state.chat("rebound").unwrap().phase,
        Phase::Ended(_)
    ));
}

#[cfg(unix)]
#[test]
fn recovery_answers_waiting_chats_once_and_keeps_held_chats_manual() {
    let mut state = State::default();
    state.scheduler.begin_recovery();
    let mut peers = Vec::new();
    for id in ["normal", "held"] {
        let ((reader, writer), peer) = connection::pair();
        peers.push((reader, peer));
        let mut chat = chat(id, Some(writer));
        let mut snapshot = serde_json::to_value(Transcript::default()).unwrap();
        snapshot["modes"] = json!({"current":"full-access", "available":[]});
        snapshot["permissions"] = json!([{"id":7, "title":"Edit",
            "options":[{"id":"once", "kind":"allow_once", "name":"Yes"}]}]);
        chat.transcript = Some(serde_json::from_value(snapshot).unwrap());
        state.chats.push(chat);
    }
    recover_permissions(
        &mut state,
        std::collections::HashSet::from(["held".to_owned()]),
    );
    let normal = state.chat_mut("normal").unwrap();
    assert_eq!(normal.writer.as_ref().unwrap().answered.len(), 1);
    // Another server event can arrive before it removes the request.
    assert!(answer_own(normal, false));
    assert_eq!(normal.writer.as_ref().unwrap().answered.len(), 1);
    assert!(
        state
            .chat("held")
            .unwrap()
            .writer
            .as_ref()
            .unwrap()
            .answered
            .is_empty()
    );
    assert!(
        matches!(read_frame::<_, ClientMessage>(&mut peers[0].1.0).unwrap(),
        Some(ClientMessage::Command { command: Command::Answer { permission, .. }, .. }) if permission.0 == 7)
    );
}
