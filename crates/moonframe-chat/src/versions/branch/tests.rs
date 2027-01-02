use {
    super::*,
    crate::{
        commands,
        versions::tests::{App, state, transcript},
    },
    herdr_chat_protocol::{Attachment, Command, CommandId, Queued},
    serde_json::json,
};

fn checkpoint(app: &App, prompt: &str, ticks: u32) {
    let msg = json!({"prompt":prompt,"checkpoint":true,"state":state(ticks)});
    before(&app.shared, "shell", "a", &msg)
        .unwrap()
        .write(&app.shared)
        .unwrap();
}

#[test]
fn fork_uses_the_pre_prompt_version_and_independent_state_even_for_repeated_prompts() {
    let app = App::new();
    app.file("window-1/main.luau", "old window");
    app.file("window-1/APP.md", "old spec");
    app.turn(&["make a list"], 1);
    checkpoint(&app, "again", 1);
    app.turn(&["make a list", "again"], 1);
    checkpoint(&app, "again", 2);
    app.file("window-1/main.luau", "revised window");
    app.file("window-1/APP.md", "revised spec");
    app.turn(&["make a list", "again", "again"], 2);
    for (key, ticks) in [("e2", 1), ("e3", 2)] {
        let copy = Copy::read(&app.shared, &json!({"branch_from":"a","before":key})).unwrap();
        assert_eq!(copy.state, Some(state(ticks)));
        assert_eq!(copy.history.draft.as_deref(), Some("again"));
        assert_eq!(
            copy.history.context().matches("again").count(),
            (ticks - 1) as usize
        );
        assert_eq!(copy.files.as_ref().unwrap()["main.luau"], b"old window");
        let cwd = app.mods().join(format!("window-{}", ticks + 1));
        fs::create_dir_all(&cwd).unwrap();
        let new = Chat::starting(
            key.into(),
            "shell".into(),
            "claude".into(),
            cwd.display().to_string(),
        );
        copy.plant(&app.shared, &new).unwrap();
        assert_eq!(fs::read(cwd.join("APP.md")).unwrap(), b"old spec");
        fs::write(cwd.join("main.luau"), "independent").unwrap();
    }
    assert_eq!(app.text("window-1/main.luau"), "revised window");
    assert_eq!(app.text("window-1/APP.md"), "revised spec");
}

#[test]
fn duplicate_has_current_state_but_no_draft_and_a_fork_never_guesses() {
    let app = App::new();
    app.file("window-1/main.luau", "current");
    app.turn(&["one", "two"], 1);
    let copy = Copy::read(&app.shared, &json!({"branch_from":"a","state":state(9)})).unwrap();
    assert_eq!(copy.state, Some(state(9)));
    assert_eq!(copy.files.unwrap()["main.luau"], b"current");
    assert!(copy.history.draft.is_none());
    assert!(copy.history.context().contains("two"));
    let mut msg = json!({"branch_from":"a","before":"e2"});
    assert!(Copy::read(&app.shared, &msg).is_err());
    msg["text_only"] = true.into();
    let fork = Copy::read(&app.shared, &msg).unwrap();
    assert!(fork.files.is_none() && fork.state.is_none());
    assert!(!fork.history.context().contains("two"));
    assert_eq!(fork.history.draft.as_deref(), Some("two"));
    msg["before"] = "e99".into();
    assert!(Copy::read(&app.shared, &msg).is_err());
    lock(&app.shared).chats[0].owner = "other".into();
    assert!(Copy::read(&app.shared, &json!({"branch_from":"a"})).is_err());
}

#[test]
fn the_first_prompt_can_precede_the_window_and_changed_history_is_refused() {
    let app = App::new();
    lock(&app.shared).chats[0].fresh = true;
    checkpoint(&app, "first", 0);
    app.file("window-1/main.luau", "now here");
    app.turn(&["first"], 1);
    let msg = json!({"branch_from":"a","before":"e1"});
    assert!(Copy::read(&app.shared, &msg).unwrap().files.is_none());
    lock(&app.shared).chats[0].transcript = Some(transcript("idle", &["different"]));
    assert!(Copy::read(&app.shared, &msg).is_err());
}

#[test]
fn only_the_matching_window_reply_completes_a_prompt_checkpoint() {
    let app = App::new();
    app.file("window-1/main.luau", "first");
    app.turn(&["one"], 1);
    let msg = json!({"prompt":"two","checkpoint":true,"snapshot_id":"current"});
    before(&app.shared, "shell", "a", &msg)
        .unwrap()
        .sent(&app.shared, &msg);
    let reply = json!({"prompt_state":"current","chat":"a","state":state(8)});
    complete(&app.shared, "another", &reply);
    complete(
        &app.shared,
        "shell",
        &json!({"prompt_state":"old","chat":"a"}),
    );
    assert!(lock(&app.shared).chats[0].past.checkpoint.is_some());
    app.file("window-1/main.luau", "second");
    app.turn(&["one", "two"], 2);
    complete(&app.shared, "shell", &reply);
    assert!(lock(&app.shared).chats[0].past.checkpoint.is_none());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let copy = loop {
        if let Ok(copy) = Copy::read(&app.shared, &json!({"branch_from":"a","before":"e2"})) {
            break copy;
        }
        assert!(std::time::Instant::now() < until, "checkpoint never saved");
        thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(copy.state, Some(state(8)));
    assert_eq!(copy.files.unwrap()["main.luau"], b"first");
}

#[test]
fn queued_edit_retains_original_context_and_files_and_refuses_a_stale_token() {
    let app = App::new();
    let mut state = lock(&app.shared);
    let id = CommandId::random();
    let token = CommandId::random();
    let mut t = transcript("working", &["first"]);
    t.queued.push(Queued {
        id,
        edit_token: Some(token),
        held: false,
        guest: None,
        steered: false,
        text: moonframe_chat_view::frame("private", "old"),
        attachments: vec![Attachment {
            path: "notes.md".into(),
        }],
    });
    state.chats[0].transcript = Some(t);
    let msg = json!({"edit_queued":id,"token":token,"replacement":"new"});
    assert_eq!(
        commands::edit_queued(&state, "a", &msg).unwrap(),
        Command::EditQueued {
            id,
            edit_token: token,
            text: moonframe_chat_view::frame("private", "new"),
            keep: vec![0],
            attachments: vec![]
        }
    );
    state.chats[0].transcript.as_mut().unwrap().queued[0].edit_token = Some(CommandId::random());
    assert!(commands::edit_queued(&state, "a", &msg).is_err());
}
