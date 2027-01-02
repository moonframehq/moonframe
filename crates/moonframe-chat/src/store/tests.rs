use {
    super::*,
    crate::tests::{chats, host, message, replies},
    herdr_chat_protocol::thread::ThreadId,
    moonframe_providers::Native,
    std::{
        fs,
        time::{Duration, Instant},
    },
};

const OPTIONS: &str =
    r#"{"history":true,"starters":["shell"],"store":"STORE","program":"/missing/sheprd-acp"}"#;

#[test]
fn last_session_and_thread_survive_shutdown_before_publish_and_history_eviction() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("chats.json");
    let thread = ThreadId::random();
    {
        let (app, ..) = chats(dir.path(), OPTIONS);
        let mut state = lock(&app.state);
        let mut chat = Chat::starting(
            "1-1".into(),
            "shell".into(),
            "moltis".into(),
            "/home/work".into(),
        );
        chat.session = Some("original".into());
        chat.thread_id = Some(thread);
        chat.phase = Phase::Live;
        chat.context = Some("private-context".into());
        chat.settings = Some(crate::offers::Launch {
            encoded: "private-settings".into(),
            pin: Some("private-choice".into()),
        });
        state.chats.push(chat);
        state.unsaved = true;
        // Simulate an ACP update after the last publish and immediately quit.
    }
    let record = fs::read_to_string(&file).unwrap();
    assert!(!record.contains("private-"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o077, 0);
    }
    let (mut app, handle, seen) = chats(dir.path(), OPTIONS);
    {
        let mut state = lock(&app.state);
        let chat = state.chat("1-1").unwrap();
        assert_eq!(chat.thread_id, Some(thread));
        assert_eq!(chat.session.as_deref(), Some("original"));
        assert!(matches!(&chat.phase,Phase::Ended(why) if why == wake::ASLEEP));
        state.chats.clear();
    }
    app.receive(
        &handle,
        "shell",
        message(r#"{"open_past":"1-1","id":"past"}"#),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while !replies(&seen).iter().any(|r| r["reply"] == "past") {
        assert!(Instant::now() < deadline);
        app.tick(&handle);
        std::thread::sleep(Duration::from_millis(5));
    }
    let state = lock(&app.state);
    let chat = state.chat("1-1").unwrap();
    assert_eq!(chat.thread_id, Some(thread));
    assert_eq!(chat.session.as_deref(), Some("original"));
    assert!(chat.held.is_empty());
}

#[test]
fn foreign_profiles_and_damaged_remote_or_thread_records_never_start_locally() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat.json");
    let (handle, _) = host(&json!({"store":path}).to_string(), dir.path());
    for agent in ["moltis", "lumen"] {
        let base = json!({"id":"1-1","owner":"shell","agent":agent,"cwd":"/","session":"s"});
        for (key, value) in [
            ("profile", json!("other")),
            ("host", json!({"name":"a server"})),
            (
                "cwd",
                json!("~/.local/state/moonframe/chats/0123456789abcdef0123456789abcdef/window-1"),
            ),
            ("thread", json!("bad")),
        ] {
            let mut data = json!({"chats":[base]});
            if key == "profile" {
                data[key] = value;
            } else {
                data["chats"][0][key] = value;
            }
            let saved = data.to_string();
            fs::write(&path, &saved).unwrap();
            let mut app = Chats::default();
            app.isolated = true;
            assert!(app.start(&handle).is_err());
            assert!(lock(&app.state).chats.is_empty());
            drop(app);
            assert_eq!(fs::read_to_string(&path).unwrap(), saved);
        }
    }
}
