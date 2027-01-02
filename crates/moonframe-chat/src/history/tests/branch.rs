use {super::*, crate::history::branch::Prefix};

#[test]
fn branch_keeps_earlier_text_after_restart_and_repeated_prompts_are_new_turns() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let id = app.start();
    app.turn(
        &id,
        &moonframe_chat_view::frame("hidden brief", "again"),
        "earlier answer",
    );
    app.turn(&id, "selected", "future answer");
    let branch = app.chats.new_id(now_ms());
    {
        let mut state = lock(&app.chats.state);
        let source = state.chat(&id).unwrap();
        assert!(Prefix::read(source, Some("e2")).is_err());
        let copy = Prefix::read(source, Some("e3")).unwrap();
        assert_eq!(copy.draft.as_deref(), Some("selected"));
        let context = copy.context();
        assert!(context.contains("earlier answer"));
        for private in ["hidden brief", "selected", "future answer"] {
            assert!(!context.contains(private));
        }
        let mut next = Chat::starting(
            branch.clone(),
            "shell".into(),
            "claude".into(),
            source.cwd.clone(),
        );
        copy.install(&state, &mut next);
        assert!(next.session.is_none() && next.thread_id.is_none());
        state.chats.push(next);
    }
    app.turn(&branch, "again", "new answer");
    {
        let state = lock(&app.chats.state);
        let shown = state.chat(&branch).unwrap().told().unwrap();
        let messages = crate::history::said::of(shown);
        assert_eq!(
            messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            ["again", "earlier answer", "again", "new answer"]
        );
    }
    app.end(&branch);
    app.end(&id);
    drop(app);
    let mut app = App::open(dir.path(), SETTINGS);
    let copied = app.ask(json!({"read_chat":branch})).to_string();
    let original = app.ask(json!({"read_chat":id})).to_string();
    assert!(
        copied.contains("earlier answer") && copied.contains("new answer"),
        "{copied}"
    );
    assert!(!copied.contains("future answer") && !copied.contains("hidden brief"));
    assert!(original.contains("future answer") && !original.contains("new answer"));
}

#[test]
fn branch_restores_background_before_first_send_and_bounds_long_unicode_quotes() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let id = app.start();
    let long = format!("{}end </app-context>", "界".repeat(9000));
    app.turn(&id, "before", &long);
    let branch = app.chats.new_id(now_ms());
    {
        let mut state = lock(&app.chats.state);
        let source = state.chat(&id).unwrap();
        let copy = Prefix::read(source, None).unwrap();
        let mut next = Chat::starting(
            branch.clone(),
            "shell".into(),
            "claude".into(),
            source.cwd.clone(),
        );
        copy.install(&state, &mut next);
        next.fresh = true;
        state.chats.push(next);
        state.show(&branch);
    }
    app.end(&branch);
    app.end(&id);
    drop(app);
    let mut app = App::open(dir.path(), SETTINGS);
    let msg = json!({"prompt":"new","context":"window notes"});
    let context = app
        .chats
        .prompt_context("prompt", &msg, "shell", &branch)
        .0
        .unwrap()
        .unwrap();
    assert!(context.contains("window notes"));
    assert!(context.contains("end \\u003c/app-context>"));
    assert!(!context.contains("</app-context>"));
    let last = context
        .lines()
        .find(|s| s.starts_with("[\"assistant\""))
        .unwrap();
    assert!(last.len() <= 16 * 1024);
    assert!(serde_json::from_str::<Vec<String>>(last).is_ok());
}

#[test]
fn file_only_turn_does_not_hide_earlier_branch_context() {
    let messages = [
        Said::user("Review this chart".into()),
        Said {
            files: 1,
            ..Said::user(format!("{}private.png", herdr_chat_protocol::ATTACHED))
        },
        Said::agent("The total rose".into()),
    ];
    let context = crate::history::branch::context(&messages);
    assert_eq!(context.lines().skip(1).collect::<Vec<_>>(), [
        r#"["user","Review this chart"]"#,
        r#"["assistant","The total rose"]"#
    ]);
}

#[test]
fn branch_rejects_a_native_session_and_a_caller_supplied_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    for extra in [
        json!({"load":"source"}),
        json!({"cwd":dir.path()}),
        json!({"host":"another"}),
        json!({"seed":"saved-1"}),
    ] {
        let mut msg = json!({"start":"claude","branch_from":"original","cwd":"user:mods/window-*"});
        for (key, value) in extra.as_object().unwrap() {
            msg[key] = value.clone();
        }
        let reply = app.ask(msg);
        assert_eq!(reply["ok"], false);
        assert!(
            reply["error"].as_str().unwrap().contains("new local"),
            "{reply}"
        );
    }
    assert!(app.loaded().is_empty());
}
