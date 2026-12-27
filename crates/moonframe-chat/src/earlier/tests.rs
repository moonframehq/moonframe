use {
    super::*,
    crate::{
        Chat, State, connection, link,
        tests::{Seen, host, replies},
    },
    herdr_chat_protocol::{
        Change, ClientMessage, Cursor, EntryKind, ServerMessage, Transcript, VERSION, read_frame,
        write_frame,
    },
    std::{sync::Arc, thread},
};

fn said(ids: std::ops::Range<u64>) -> Vec<Entry> {
    ids.map(|id| Entry {
        id: EntryId(id),
        kind: EntryKind::User {
            text: format!("prompt {id}"),
            files: 0,
            note: None,
            guest: None,
        },
    })
    .collect()
}

/// A chat whose transcript has `entries`, and with `truncated` had more.
fn state(entries: Vec<Entry>, truncated: bool) -> Arc<Mutex<State>> {
    let mut chat = Chat::starting("c".into(), "chat".into(), "claude".into(), "/".into());
    chat.phase = Phase::Live;
    let mut transcript = Transcript::new("Claude");
    transcript.entries = entries;
    transcript.truncated = truncated;
    chat.transcript = Some(transcript);
    let shared: Arc<Mutex<State>> = Arc::default();
    lock(&shared).chats.push(chat);
    shared
}

fn asks(shared: &Mutex<State>, before: &str) -> Result<Option<Value>, String> {
    let message = json!({ "earlier": before, "chat": "c", "id": { "page": before } });
    ask(shared, ("chat", "chat"), &message)
}

fn keys(answer: &Value) -> Vec<&str> {
    let rows = answer["rows"].as_array().unwrap();
    rows.iter()
        .map(|row| row["key"].as_str().unwrap())
        .collect()
}

#[test]
fn pages_go_back_to_the_first_row() {
    let shared = state(said(1..151), false);
    let mut before = "e151".to_owned();
    let mut seen = Vec::new();
    loop {
        let answer = asks(&shared, &before).unwrap().unwrap();
        let page = keys(&answer);
        assert!(page.len() <= LIMITS.rows);
        before = page[0].to_owned();
        seen.splice(0..0, page.into_iter().map(str::to_owned));
        assert_eq!(answer["missing"], false);
        if answer["more"] == false {
            break;
        }
    }
    let all: Vec<_> = (1..151).map(|id| format!("e{id}")).collect();
    assert_eq!(seen, all);
}

#[test]
fn only_the_module_whose_chat_it_is_reads_it() {
    let shared = state(said(1..9), false);
    let message = json!({ "earlier": "e5", "chat": "c" });
    assert!(ask(&shared, ("mail", "mail"), &message).is_err());
    assert!(asks(&shared, "5").is_err());
    assert!(asks(&shared, "nonsense").is_err());
}

/// The call `id`, which changed `files` files.
fn call(id: u64, files: usize) -> Entry {
    use herdr_chat_protocol::{Tool, ToolContent, ToolKind, ToolStatus};
    let mut content: Vec<_> = (0..files)
        .map(|file| ToolContent::Diff {
            new: "one\n".into(),
            old: None,
            path: format!("src/{id}/{file}.rs"),
        })
        .collect();
    content.push(ToolContent::Text { text: "ok".into() });
    Entry {
        id: EntryId(id),
        kind: EntryKind::Tool(Tool {
            call_id: format!("t{id}"),
            content,
            kind: ToolKind::Edit,
            locations: Vec::new(),
            parent: None,
            started_ms: Some(1),
            status: ToolStatus::Completed,
            title: "Edit".into(),
        }),
    }
}

#[test]
fn a_page_stays_within_the_values_a_message_holds() {
    // Groups of calls that each changed files, between prompts.
    let entries = (1..2_000).map(|id| match id % 26 {
        0 => said(id..id + 1).remove(0),
        _ => call(id, 1),
    });
    let shared = state(entries.collect(), false);
    let answer = asks(&shared, "e2000").unwrap().unwrap();
    assert_eq!(answer["more"], true);
    assert!(room::values(&answer) < moonframe_providers::MAX_ENTRIES);
    assert!(moonframe_providers::from_json(&answer).is_ok());
}

#[test]
fn a_page_of_long_messages_has_fewer_of_them() {
    let long = "word ".repeat(8 * 1024);
    let mut entries = said(1..61);
    for entry in &mut entries {
        entry.kind = EntryKind::Agent { text: long.clone() };
    }
    let shared = state(entries, false);
    let answer = asks(&shared, "e61").unwrap().unwrap();
    let page = keys(&answer);
    assert!(page.len() > 1 && page.len() * long.len() <= MAX_BYTES);
    assert_eq!(page.last(), Some(&"e60"));
    assert_eq!(answer["more"], true);
}

#[test]
fn a_group_too_large_for_a_message_names_fewer_files() {
    let mut entries: Vec<_> = (1..25).map(|id| call(id, 100)).collect();
    entries.extend(said(25..26));
    let shared = state(entries, false);
    let answer = asks(&shared, "e25").unwrap().unwrap();
    assert_eq!(keys(&answer), ["e1"]);
    assert!(moonframe_providers::from_json(&answer).is_ok());
    let items = answer["rows"][0]["items"].as_array().unwrap();
    assert_eq!(items.len(), 24);
    for item in items {
        assert_eq!(item["files"].as_array().unwrap().len(), MAX_FILES);
        assert_eq!(item["more_files"], 100 - MAX_FILES);
        assert!(item["output_key"].is_string());
    }
}

#[test]
fn what_an_ended_chat_let_go_of_is_missing() {
    let shared = state(said(100..110), true);
    lock(&shared).chats[0].phase = Phase::Ended("done".into());
    // Those it has, then none.
    assert_eq!(asks(&shared, "e105").unwrap().unwrap()["more"], true);
    let answer = asks(&shared, "e100").unwrap().unwrap();
    assert_eq!(answer["rows"], json!([]));
    assert_eq!(
        (&answer["more"], &answer["missing"]),
        (&json!(false), &json!(true))
    );
}

/// A chat's program that has every entry on disk but gives the last two in
/// its snapshot, and the older ones a page of two at a time.
#[test]
fn rows_the_transcript_let_go_of_come_from_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, seen): (Handle, Seen) = host("{}", dir.path());
    let shared = state(Vec::new(), false);
    let (stream, (mut heard, mut server)) = connection::pair();
    let client = {
        let shared = Arc::clone(&shared);
        thread::spawn(move || link::session(&shared, &handle, "c", stream))
    };
    let hello = read_frame::<_, ClientMessage>(&mut heard).unwrap();
    assert!(
        matches!(hello, Some(ClientMessage::Hello { revision, initial_tail: 0, .. }) if revision >= 8)
    );
    let mut transcript = Transcript::new("Claude");
    transcript.entries = said(5..7);
    transcript.truncated = true;
    for message in [
        ServerMessage::Welcome {
            agent: "claude".into(),
            pane: None,
            version: VERSION,
        },
        ServerMessage::Snapshot {
            cursor: Cursor::new_epoch(),
            transcript: Box::new(transcript),
        },
        ServerMessage::Change {
            cursor: Cursor::new_epoch(),
            change: Change::Status {
                status: herdr_chat_protocol::Status::Idle,
            },
        },
    ] {
        write_frame(&mut server, &message).unwrap();
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let wait = |done: &dyn Fn() -> bool| {
        while !done() {
            assert!(std::time::Instant::now() < until, "nothing came");
            thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    wait(&|| {
        let state = lock(&shared);
        let transcript = state.chats[0].transcript.as_ref().unwrap();
        transcript.status == herdr_chat_protocol::Status::Idle && !transcript.entries.is_empty()
    });
    // The transcript's own first.
    assert_eq!(keys(&asks(&shared, "e6").unwrap().unwrap()), ["e5"]);
    for (before, page, has_more) in [(5, 3..5, true), (3, 1..3, false)] {
        let sent = asks(&shared, &format!("e{before}")).unwrap();
        assert_eq!(sent, None, "answered as the program does");
        let Some(ClientMessage::Command {
            id,
            command: Command::LoadHistory { before: asked, .. },
        }) = read_frame(&mut heard).unwrap()
        else {
            panic!("no history asked for");
        };
        assert_eq!(asked, EntryId(before));
        for message in [
            ServerMessage::History {
                id,
                entries: page
                    .clone()
                    .map(|id| match id {
                        1 => call(id, 1),
                        _ => said(id..id + 1).remove(0),
                    })
                    .collect(),
                has_more,
                trimmed: !has_more,
            },
            ServerMessage::Ack { id, rejected: None },
        ] {
            write_frame(&mut server, &message).unwrap();
        }
        let tag = json!({ "page": format!("e{before}") });
        wait(&|| replies(&seen).iter().any(|reply| reply["reply"] == tag));
        let replies = replies(&seen);
        let mut of = replies.iter().filter(|reply| reply["reply"] == tag);
        let reply = of.next().unwrap();
        let wanted: Vec<_> = page.clone().map(|id| format!("e{id}")).collect();
        assert_eq!(keys(reply), wanted);
        if page.start == 1 {
            let read = &reply["rows"][0]["items"][0];
            assert_eq!(read["detail"], "ok");
            assert!(read.get("output_key").is_none(), "nothing has the rest");
        }
        assert_eq!(
            (&reply["ok"], &reply["action"]),
            (&json!(true), &json!("earlier"))
        );
        assert_eq!(reply["more"], has_more);
        assert_eq!(reply["missing"], !has_more);
        assert!(of.next().is_none(), "answered once");
    }
    drop((heard, server));
    client.join().unwrap();
    // They are the reader's, and no part of the chat here.
    let state = lock(&shared);
    assert_eq!(state.chats[0].transcript.as_ref().unwrap().entries.len(), 2);
}
