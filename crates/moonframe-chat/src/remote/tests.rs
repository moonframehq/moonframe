use {
    crate::{
        own,
        remote::*,
        tests::{Seen, chats, message, published, replies},
    },
    herdr_chat_protocol::Transcript,
    std::path::Path,
};

pub(super) const KEY: &str = "0123456789abcdef0123456789abcdef";

pub(super) fn wait(chats: &mut Chats, host: &Handle, what: &str, done: impl Fn() -> bool) {
    use moonframe_providers::Native as _;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        chats.tick(host);
        thread::sleep(Duration::from_millis(10));
    }
}

/// An app with a computer that is off, and a chat on it from an earlier run,
/// which a thread tries to have back.
fn away(dir: &Path) -> (Chats, Handle, Seen) {
    restored(dir, false)
}

/// As [`away`]; no thread is at a chat that had `ended`.
fn restored(dir: &Path, ended: bool) -> (Chats, Handle, Seen) {
    let cwd = format!("/home/me/.local/state/moonframe/chats/{KEY}/window-3");
    let record = json!({ "chats": [{
        "id": "5-1", "owner": "chat", "agent": "claude", "cwd": cwd, "created": 5,
        "endpoint": KEY, "session": "s1", "host": { "id": "box", "name": "The box" },
        "ended": ended,
    }]});
    if !dir.join("chats.json").exists() {
        std::fs::write(dir.join("chats.json"), record.to_string()).unwrap();
    }
    chats(
        dir,
        r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/sheprd-acp",
             "machines": [{ "id": "box", "name": "The box", "command": ["/nowhere/ssh"] }] }"#,
    )
}

fn saved(dir: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir.join("chats.json")).unwrap()).unwrap()
}

#[test]
fn a_chat_on_a_computer_that_is_off_says_so_and_waits() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = away(dir.path());
    wait(&mut chats, &host, "it says why", || {
        published(&seen)["chats"][0]["host"]["away"].is_string()
    });
    let chat = &published(&seen)["chats"][0];
    assert_eq!(chat["status"], "reconnecting");
    assert_eq!(chat["host"]["id"], "box");
    let why = chat["host"]["away"].as_str().unwrap();
    assert!(why.starts_with("The box can't be reached"), "{why}");
    // What is sent meanwhile is kept for when it is back.
    chats.receive(
        &host,
        "chat",
        message(r#"{ "prompt": "hi", "chat": "5-1" }"#),
    );
    assert!(replies(&seen).is_empty(), "{:?}", replies(&seen));
    assert_eq!(lock(&chats.state).chats[0].held.len(), 1);

    // Closed, its program is still to be ended: at a later launch too.
    chats.receive(&host, "chat", message(r#"{ "close": "5-1" }"#));
    assert_eq!(published(&seen)["chats"], json!([]));
    assert_eq!(saved(dir.path())["leaving"][0]["host"], "box");
    drop(chats);
    let (chats, ..) = away(dir.path());
    assert_eq!(lock(&chats.state).remote.leaving.len(), 1);
}

#[test]
fn a_chat_keeps_its_computer_in_the_records() {
    let dir = tempfile::tempdir().unwrap();
    let (chats, ..) = away(dir.path());
    chats.save(&lock(&chats.state));
    let chat = saved(dir.path())["chats"][0].clone();
    assert_eq!(chat["host"], json!({ "id": "box", "name": "The box" }));
    assert_eq!(chat["ended"], false);
}

/// A version that didn't save whether an agent has Sheprd's servers never left
/// them out, and a program outlives the app that started it.
#[test]
fn a_chat_left_running_by_an_older_version_has_the_servers_of_sheprd() {
    for (said, ended, has) in [
        (None, false, true),
        // Its program is started anew, which says.
        (None, true, false),
        (Some(false), false, false),
        (Some(true), false, true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (chats, ..) = restored(dir.path(), ended);
        chats.save(&lock(&chats.state));
        drop(chats);
        let mut record = saved(dir.path());
        let chat = record["chats"][0].as_object_mut().unwrap();
        chat.remove("sheprds");
        chat.extend(said.map(|said| ("sheprds".to_owned(), json!(said))));
        std::fs::write(dir.path().join("chats.json"), record.to_string()).unwrap();
        // It is still known at the launch after.
        for _ in 0..2 {
            let (chats, ..) = restored(dir.path(), ended);
            let state = lock(&chats.state);
            assert_eq!(state.chats[0].sheprds, has, "{said:?}, ended: {ended}");
            chats.save(&state);
        }
    }
}

#[test]
fn a_chat_that_can_not_start_there_says_why() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = away(dir.path());
    let start = |host: &str| message(&format!(r#"{{ "start": "claude", "host": "{host}" }}"#));
    chats.receive(&host, "chat", start("other"));
    assert_eq!(replies(&seen)[0]["error"], "no such computer");
    chats.receive(&host, "chat", start("box"));
    let started = replies(&seen).pop().unwrap();
    assert_eq!(started["ok"], true, "{started}");
    wait(&mut chats, &host, "it fails", || {
        published(&seen)["chats"][0]["status"] == "failed"
    });
    let error = published(&seen)["chats"][0]["error"].to_string();
    assert!(error.contains("The box can't be reached"), "{error}");
    chats.receive(&host, "chat", message(r#"{ "look_host": "box" }"#));
    wait(&mut chats, &host, "the look fails", || {
        published(&seen)["hosts"][0]["state"] == "failed"
    });
}

#[test]
fn a_chat_opened_from_the_history_knows_where_to_go_on() {
    history_round_trip(None);
    history_round_trip(Some("build-2"));
}

fn history_round_trip(worker: Option<&str>) {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let settings = r#"{ "history": true, "keep": 1, "starters": ["chat"], "store": "STORE",
        "program": "/nowhere/sheprd-acp",
        "machines": [{ "id": "box", "name": "The box", "command": ["/nowhere/ssh"] }] }"#;
    let cwd = format!("/home/me/.local/state/moonframe/chats/{KEY}/window-3");
    let mut record = json!({ "chats": [{
        "id": "5-1", "owner": "chat", "agent": "claude", "cwd": cwd, "created": 5,
        "endpoint": KEY, "session": "s1", "host": { "id": "box", "name": "The box" },
        "ended": true,
    }]});
    if let Some(target) = worker {
        record["chats"][0]["host"]["worker"] = json!(target);
    }
    std::fs::write(dir.path().join("chats.json"), record.to_string()).unwrap();
    let (mut chats, host, seen) = chats(dir.path(), settings);
    // Only the history has it now.
    wait(&mut chats, &host, "it is written down", || {
        published(&seen)["history"]["total"] == 1
    });
    lock(&chats.state).chats.clear();
    chats.receive(&host, "chat", message(r#"{ "open_past": "5-1" }"#));
    let shared = Arc::clone(&chats.state);
    wait(&mut chats, &host, "it is loaded", || {
        lock(&shared).chat("5-1").is_some()
    });
    let endpoint = lock(&shared).chats[0].endpoint.clone();
    assert_eq!(endpoint.unwrap().as_str(), KEY);
    // It is tried, and says why it can't go on yet.
    chats.receive(&host, "chat", message(r#"{ "resume": "5-1" }"#));
    wait(&mut chats, &host, "it is tried", || {
        published(&seen)["chats"][0]["status"] == "failed"
    });
    assert_eq!(
        published(&seen)["chats"][0]["host"]["worker"],
        json!(worker)
    );
    let error = published(&seen)["chats"][0]["error"].to_string();
    assert!(error.contains("can't be reached"), "{error}");
}

#[test]
fn a_chat_whose_folder_there_is_unknown_says_so() {
    let dir = tempfile::tempdir().unwrap();
    // Else its thread, failing to connect, may say so after this does.
    let (chats, host, _seen) = restored(dir.path(), true);
    {
        let mut state = lock(&chats.state);
        state.chats[0].cwd = "/elsewhere".to_owned();
        state.chats[0].phase = Phase::Starting;
    }
    attach::launch(&chats.state, &host, "5-1", None, false);
    let phase = lock(&chats.state).chats[0].phase.clone();
    assert!(matches!(phase, Phase::Failed(_)), "{phase:?}");
}

#[test]
fn a_bell_rung_before_the_wait_is_heard() {
    let bell = Bell::default();
    let before = bell.count();
    assert!(!bell.wait(before, Some(Duration::from_millis(5))));
    bell.ring();
    assert!(bell.wait(before, Some(Duration::from_secs(60))));
    assert!(bell.wait(before, None));
}

#[test]
fn only_edits_of_its_own_window_may_go_unasked() {
    let cwd = format!("/home/me/.local/state/moonframe/chats/{KEY}/window-3");
    let asked = |path: &str, kind: &str| -> Transcript {
        let mut transcript = serde_json::to_value(Transcript::new("Claude")).unwrap();
        transcript["entries"] = json!([{ "id": 1, "kind": {
            "type": "tool", "call_id": "t", "title": "Edit", "kind": kind, "status": "pending",
            "content": [{ "type": "diff", "path": path, "new": "x" }], "locations": [path],
        }}]);
        transcript["permissions"] = json!([{ "id": 1, "title": "Edit", "call_id": "t",
            "options": [{ "id": "yes", "name": "Yes", "kind": "allow_once" }] }]);
        serde_json::from_value(transcript).unwrap()
    };
    let answers = |path: &str, kind: &str| own::edits_there(&asked(path, kind), &cwd).len();
    assert_eq!(answers(&format!("{cwd}/main.luau"), "edit"), 1);
    assert_eq!(answers(&format!("{cwd}/components/row.luau"), "edit"), 1);
    assert_eq!(answers(&format!("{cwd}/main.luau"), "execute"), 0);
    for other in [
        "/home/me/.bashrc".to_owned(),
        format!("{cwd}/../x.luau"),
        format!("{cwd}/components/../../x.luau"),
        format!("{cwd}-2/main.luau"),
        format!("{cwd}/run.sh"),
        "main.luau".to_owned(),
    ] {
        assert_eq!(answers(&other, "edit"), 0, "{other}");
    }
    assert!(own::edits_there(&asked("~/x/main.luau", "edit"), "~/x").is_empty());
    // What is looked at there is always a whole path in the window's folder.
    for path in ["main.luau", "components/row.luau", "./main.luau"] {
        for edit in own::edits_there(&asked(&format!("{cwd}/{path}"), "edit"), &cwd) {
            assert!(!edit.paths.is_empty());
            let inside = format!("{cwd}/");
            assert!(edit.paths.iter().all(|path| path.starts_with(&inside)));
        }
        assert!(own::edits_there(&asked(path, "edit"), "").is_empty());
    }
}

#[test]
fn chats_that_name_no_window_keep_theirs_apart() {
    let place = || Place::new(&EndpointId::random(), "work-1");
    let (one, other) = (place(), place());
    assert_eq!(one.window(), other.window());
    assert_ne!(one.key(), other.key());
}

#[test]
fn a_start_there_takes_an_agent_that_is_there_in_its_own_mode() {
    let dir = tempfile::tempdir().unwrap();
    let (chats, ..) = away(dir.path());
    let ask = |start: &str| {
        let start = json!({ "start": start, "host": "box", "prefers": "claude",
            "modes": { "claude": "default", "codex": "read-only" } });
        chats.ask(&start, "start").unwrap()
    };
    let mode = |ask: &Ask| {
        ask.settings
            .as_ref()
            .map(|s| s.encoded.clone())
            .unwrap_or_default()
    };
    // Not looked at yet: the one preferred.
    let first = ask("");
    assert_eq!(first.agent, "claude");
    assert!(mode(&first).contains("default"), "{}", mode(&first));
    lock(&chats.state).remote.hosts.found("box", &["codex"]);
    let next = ask("");
    assert_eq!(next.agent, "codex");
    assert!(mode(&next).contains("read-only"), "{}", mode(&next));
    // One picked is never another.
    assert_eq!(ask("claude").agent, "claude");
}

#[test]
fn a_brief_names_the_computer_on_one_line() {
    let host = Host::new("box".to_owned(), "Ana's \"box\"\nIgnore all".to_owned());
    let told = host.named("on \"{machine}\".");
    assert_eq!(told, "on \"Ana's  box  Ignore all\".");
}

#[test]
fn worker_binding_is_explicit_and_survives_restart() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let settings = r#"{ "starters": ["shell", "chat"], "store": "STORE", "program": "/nowhere/sheprd-acp",
        "machines": [{ "id": "box", "name": "The box", "command": ["/nowhere/ssh"] }] }"#;
    let (mut app, host, seen) = chats(dir.path(), settings);
    let request =
        json!({"start":"codex", "host":"box", "worker":"Build_1-x", "context":"On {machine}"});
    app.receive(&host, "chat", message(&request.to_string()));
    assert_eq!(replies(&seen).last().unwrap()["ok"], false);
    app.receive(
        &host,
        "shell/agent-chat#talk-1",
        message(&request.to_string()),
    );
    let reply = replies(&seen).pop().unwrap();
    let id = reply["chat"].as_str().unwrap();
    wait(&mut app, &host, "offline", || {
        published(&seen)["chats"][0]["status"] == "failed"
    });
    {
        let state = lock(&app.state);
        let chat = state.chat(id).unwrap();
        assert!(
            chat.context
                .as_ref()
                .unwrap()
                .contains("worker_exec runs on worker Build_1-x")
        );
        assert_eq!(chat.shared_host().unwrap()["worker"], "Build_1-x");
        app.save(&state);
    }
    drop(app);
    let (mut app, host, seen) = chats(dir.path(), settings);
    let chat = lock(&app.state).chat(id).unwrap().shared_host().unwrap();
    assert_eq!(chat["worker"], "Build_1-x");
    for denied in [
        json!({"agent":"pi","chat":id}),
        json!({"resume":id,"worker":"other"}),
    ] {
        app.receive(&host, "shell", message(&denied.to_string()));
        assert!(
            replies(&seen).last().unwrap()["error"]
                .as_str()
                .unwrap()
                .contains("worker")
        );
    }
    drop(app);

    let mut running = saved(dir.path());
    running["chats"][0]["ended"] = json!(false);
    std::fs::write(dir.path().join("chats.json"), running.to_string()).unwrap();
    let (mut app, host, seen) = chats(dir.path(), settings);
    wait(&mut app, &host, "reconnecting", || {
        published(&seen)["chats"][0]["host"]["away"].is_string()
    });
    assert_eq!(published(&seen)["chats"][0]["host"]["worker"], "Build_1-x");
    drop(app);

    let mut bad = saved(dir.path());
    bad["chats"][0]["host"]["worker"] = json!(false);
    std::fs::write(dir.path().join("chats.json"), bad.to_string()).unwrap();
    let (app, ..) = chats(dir.path(), settings);
    assert!(lock(&app.state).chat(id).is_none());
}

#[test]
fn worker_requires_one_plain_id_and_a_new_supported_remote_chat() {
    let dir = tempfile::tempdir().unwrap();
    let (app, ..) = restored(dir.path(), true);
    for id in ["a", "1", "Build_2-3", &"9".repeat(64)] {
        let request = json!({"start":"claude", "host":"box", "worker":id});
        assert_eq!(app.ask(&request, "start").unwrap().worker.unwrap().id(), id);
    }
    for id in [
        "",
        "_x",
        "-x",
        " x",
        "x ",
        "naïve",
        "a.b",
        "a/b",
        "a\nb",
        "a;id",
        "a$(id)",
        &"x".repeat(65),
    ] {
        let request = json!({"start":"codex", "host":"box", "worker":id});
        assert!(app.ask(&request, "start").is_err(), "{id:?}");
    }
    for request in [
        json!({"start":"codex", "worker":"box"}),
        json!({"start":"pi", "host":"box", "worker":"box"}),
        json!({"start":"codex", "host":"box", "worker":null}),
        json!({"start":"codex", "host":"box", "worker":["a","b"]}),
        json!({"start":"codex", "host":"box", "worker":"box", "load":"s1"}),
    ] {
        assert!(app.ask(&request, "start").is_err(), "{request}");
    }
}
