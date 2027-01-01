//! Exercise the real connection and command paths against in-memory snapshots.
use {
    super::*,
    crate::{
        Chats, commands, offers, project,
        remote::Host,
        tests::{host, replies},
    },
    herdr_chat_protocol::{
        Attachment, Harnesses, Permission, PermissionId, PermissionKind, PermissionOption, Status,
        thread::ThreadId,
    },
    moonframe_chat_view::Limits,
};

fn connect(app: &Chats, host: &Handle, t: Transcript) -> Reader {
    let mut input = vec![];
    write_frame(&mut input, &ServerMessage::Snapshot {
        cursor: Cursor::new_epoch(),
        transcript: Box::new(t),
    })
    .unwrap();
    let ((_, writer), (mut heard, _)) = connection::pair();
    assert!(!session(&app.state, host, "c", (input.as_slice(), writer)));
    assert!(matches!(
        read_frame(&mut heard).unwrap(),
        Some(ClientMessage::Hello { since: None, .. })
    ));
    heard
}

fn session_on(model: &str) -> Transcript {
    let mut t = Transcript::new("Lumen");
    t.status = Status::Idle;
    t.harnesses = Some(Harnesses {
        current: Some(Agent::Moltis),
        available: vec![Agent::Moltis],
    });
    t.session = Some(serde_json::from_value(json!({"id":"native"})).unwrap());
    t.options = serde_json::from_value(json!([{
        "id":"model","name":"Model","category":"model",
        "kind":{"type":"select","current":model,"choices":[{"id":model,"name":model}]}
    }]))
    .unwrap();
    t
}

fn pinned(remote: bool) -> Chats {
    let app = Chats::default();
    let mut chat = Chat::starting("c".into(), "shell".into(), "moltis".into(), "/".into());
    if remote {
        chat.host = Some(Host::new("remote".into(), "box".into()));
    }
    let inventory = offers::parse(
        &json!({"agents":[{"agent":"moltis","options":session_on("a").options}]}).to_string(),
    );
    chat.settings = offers::settings(&json!({}), "moltis", &inventory).unwrap();
    let mut state = lock(&app.state);
    state.agents = vec!["moltis".into()];
    state.chats.push(chat);
    drop(state);
    app
}

#[test]
fn the_first_prompt_never_reaches_a_replacement_model() {
    for (actual, remote, already_live) in [
        ("b", false, false),
        ("b", true, false),
        ("b", false, true),
        ("a", false, false),
        ("a", false, true),
    ] {
        let (host, seen) = host("{}", Path::new("."));
        let app = pinned(remote);
        let files = if remote {
            vec![Attachment {
                path: "/fixture".into(),
            }]
        } else {
            vec![]
        };
        let open = || connect(&app, &host, session_on(actual));
        let peer = already_live.then(open);
        lock(&app.state)
            .submit(
                &host,
                "shell",
                "c",
                commands::typed("private".into(), files),
                (json!("ticket"), "prompt"),
            )
            .unwrap();
        let mut heard = peer.unwrap_or_else(open);
        assert_eq!(lock(&app.state).chats[0].waiting(), 1);
        app.send_held(&host);
        assert_eq!(lock(&app.state).chats[0].waiting(), 0);
        app.command("shell", "c", Command::Cancel, json!("marker"), "cancel")
            .unwrap();
        let mut next = || read_frame::<_, ClientMessage>(&mut heard).unwrap();
        if actual == "a" {
            assert!(matches!(next(), Some(ClientMessage::Command {
                    command: Command::Prompt { text, .. }, ..
                }) if text == "private"));
        } else {
            let answers = replies(&seen);
            assert_eq!(answers[0]["reply"], "ticket");
            assert_eq!(answers[0]["ok"], false);
        }
        assert!(matches!(
            next(),
            Some(ClientMessage::Command {
                command: Command::Cancel,
                ..
            })
        ));
    }
}

#[test]
fn cancellation_during_startup_discards_the_pending_prompt() {
    let (host, seen) = host("{}", Path::new("."));
    let app = pinned(false);
    app.command(
        "shell",
        "c",
        commands::typed("private".into(), vec![]),
        json!("ticket"),
        "prompt",
    )
    .unwrap();
    let mut starting = session_on("a");
    starting.status = Status::Starting;
    let _peer = connect(&app, &host, starting);
    app.send_held(&host);
    let mut state = lock(&app.state);
    assert!(
        state
            .submit(
                &host,
                "shell",
                "c",
                Command::Cancel,
                (json!("stop"), "cancel")
            )
            .unwrap()
            .is_some()
    );
    assert_eq!(state.chats[0].waiting(), 0);
    assert!(state.pending.is_empty());
    assert_eq!(replies(&seen)[0]["ok"], false);
}

fn permission(id: u64, title: String) -> Permission {
    Permission {
        id: PermissionId(id),
        title,
        call_id: None,
        question: None,
        guest: None,
        options: vec![
            PermissionOption {
                id: "yes".into(),
                kind: PermissionKind::Other,
                name: "Proceed".into(),
            },
            PermissionOption {
                id: "no".into(),
                kind: PermissionKind::RejectOnce,
                name: "Decline".into(),
            },
        ],
    }
}

#[test]
fn reconnect_requires_a_fresh_remote_permission_and_a_matching_answer() {
    let (host, _) = host("{}", Path::new("."));
    let app = Chats::default();
    let mut remote = chat("c", None);
    remote.agent = "moltis".into();
    remote.host = Some(Host::new("remote".into(), "box".into()));
    remote.phase = Phase::Reconnecting;
    remote.cursor = Some(Cursor::new_epoch());
    remote
        .transcript
        .as_mut()
        .unwrap()
        .permissions
        .push(permission(1, "old".into()));
    assert_eq!(
        project::shown(&remote, &Limits::FULL, None, 0)[0].1["permissions"],
        json!([])
    );
    lock(&app.state).chats.push(remote);
    let answer = |id, option: &str| {
        app.command(
            "chat",
            "c",
            Command::Answer {
                permission: PermissionId(id),
                option: option.into(),
            },
            json!("answer"),
            "answer",
        )
    };
    assert!(answer(1, "yes").is_err());
    assert!(lock(&app.state).chats[0].held.is_empty());
    let mut live = session_on("a");
    live.permissions.push(permission(2, "new".into()));
    let mut heard = connect(&app, &host, live);
    assert!(answer(1, "yes").is_err());
    assert!(answer(2, "unknown").is_err());
    answer(2, "yes").unwrap();
    assert!(matches!(
        read_frame(&mut heard).unwrap(),
        Some(ClientMessage::Command {
            command: Command::Answer {
                permission: PermissionId(2),
                ..
            },
            ..
        })
    ));
}

#[test]
fn handoff_keeps_the_thread_but_never_restores_the_previous_agents_session() {
    let dir = tempfile::tempdir().unwrap();
    let settings = r#"{"starters":["shell"],"store":"STORE","program":"/missing/sheprd-acp"}"#;
    let thread = ThreadId::random();
    {
        let (app, host, _) = crate::tests::chats(dir.path(), settings);
        let mut old = Chat::starting("c".into(), "shell".into(), "codex".into(), "/".into());
        old.session = Some("old-codex".into());
        old.thread_id = Some(thread);
        lock(&app.state).chats.push(old);
        let mut live = session_on("a");
        live.session = None;
        let _peer = connect(&app, &host, live);
        let state = lock(&app.state);
        assert_eq!(state.chats[0].agent, "moltis");
        assert!(state.chats[0].session.is_none());
    }
    let (app, ..) = crate::tests::chats(dir.path(), settings);
    let state = lock(&app.state);
    let saved = state.chat("c").unwrap();
    assert_eq!(saved.thread_id, Some(thread));
    assert!(saved.session.is_none());
}

#[test]
fn the_approval_card_discloses_all_destinations_or_only_offers_rejection() {
    use moonframe_core::{AppLayer, Roots, Workspace};
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.luau"),r#"local waiting = use "chat-waiting"
return mod { view = function(_, app)
    return waiting { agent = "moltis", chat = "c", view = app.fixture, whole = { ["request-7"] = true } }
end }"#).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let roots = Roots::bundled(root, vec![], AppLayer {
        path: dir.path().into(),
        keep: vec![],
    });
    let mut workspace = Workspace::open(roots, false);
    let mut chat = chat("c", None);
    chat.agent = "moltis".into();
    let mut title = "Allow fallbacks for this chat?\nPrimary · https://primary.invalid/".to_owned();
    for index in 1..=8 {
        title.push_str(&format!(
            "\nFallback {index} · https://{index}.invalid/{}-end{index}",
            "a".repeat(2000)
        ));
    }
    for limit in [Limits::FULL, Limits::SHORT] {
        for complete in [true, false] {
            let mut t = session_on("a");
            let question = if complete {
                title.clone()
            } else {
                format!("{title}\n{}", "b".repeat(16000))
            };
            t.permissions.push(permission(7, question));
            chat.transcript = Some(t);
            let view = &project::shown(&chat, &limit, None, 0)[0].1;
            workspace.set_host("fixture", moonframe_providers::from_json(view).unwrap());
            assert!(
                workspace.problems().is_empty(),
                "{:?}",
                workspace.problems()
            );
            let drawn = format!("{:?}", workspace.slot("shell").unwrap().view());
            assert!(
                drawn.contains("Decline"),
                "{}",
                drawn.chars().take(500).collect::<String>()
            );
            assert_eq!(drawn.contains("Proceed"), complete);
            if complete {
                for index in 1..=8 {
                    assert!(drawn.contains(&format!("-end{index}")));
                }
            }
        }
    }
}
