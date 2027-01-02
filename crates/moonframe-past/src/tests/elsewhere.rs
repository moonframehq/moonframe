//! Chats copied from another computer: here, this one with another home folder.

use super::*;

const PROJECT: &str = "/srv/shop";

struct App {
    past: Past,
    host: Handle,
    seen: Arc<Mutex<Vec<Event>>>,
    asked: usize,
    // Kept until the end: the app's home.
    home: tempfile::TempDir,
}

impl App {
    /// An app whose only other computer runs scripts with `command`.
    fn new(command: &[&str]) -> Self {
        let home = tempfile::tempdir().unwrap();
        let (seen, events) = watch();
        let settings = json!({
            "readers": ["shell"], "components": ["window-*/chats-window"],
            "machines": [{ "id": "Box", "name": "The box", "command": command }],
        });
        let settings = moonframe_providers::from_json(&settings).unwrap();
        let host = Handle::new("past", Path::new("."), settings, events);
        let mut past = Past::default();
        past.home = Some(home.path().to_owned());
        past.start(&host).unwrap();
        Self {
            past,
            host,
            seen,
            asked: 0,
            home,
        }
    }

    fn asks(&mut self, from: &str, mut message: Value) -> Value {
        self.asked += 1;
        let id = format!("ask-{}", self.asked);
        message["id"] = json!(id);
        let message = moonframe_providers::from_json(&message).unwrap();
        self.past.receive(&self.host, from, message);
        answered(&self.seen, &id)
    }

    fn ask(&mut self, message: Value) -> Value {
        self.asks("shell", message)
    }

    fn copies(&self) -> usize {
        let copies = fs::read_dir(self.home.path().join("copies"));
        let folders = copies.into_iter().flatten().flatten();
        folders.filter(|entry| entry.path().is_dir()).count()
    }
}

/// Runs scripts as a login there would, with `home` and nothing of ours.
fn command(home: &Path) -> Vec<String> {
    let home = format!("HOME={}", home.display());
    let words = [
        "/usr/bin/env",
        "-i",
        &home,
        "PATH=/usr/bin:/bin:/usr/sbin:/opt/homebrew/bin",
    ];
    let words = words.into_iter().chain(["/bin/sh", "-c"]);
    words.map(str::to_owned).collect()
}

fn app(home: &Path) -> App {
    let command = command(home);
    App::new(&command.iter().map(String::as_str).collect::<Vec<_>>())
}

#[test]
fn another_computers_chats_are_copied_read_and_forgotten() {
    let there = home();
    let line =
        json!({ "type": "user", "cwd": PROJECT, "message": { "content": "Always use pnpm here" } });
    let tool = json!({ "type": "user", "cwd": PROJECT, "message": { "content": [{ "type": "tool_result", "content": "hidden output" }] } });
    write(
        there.path(),
        ".claude/projects/-srv-shop/far.jsonl",
        &format!("{line}\n{tool}\n"),
        1,
    );
    let mut app = app(there.path());

    let hosts = app.ask(json!({ "hosts": true }));
    assert_eq!(
        hosts["hosts"],
        json!([{ "id": "Box", "name": "The box", "state": "new" }])
    );
    let none = app.ask(json!({ "find": true }));
    assert_eq!(none["total"], 0, "nothing is read unasked");

    let copied = app.ask(json!({ "import": "Box" }));
    assert_eq!(copied["ok"], true, "{copied}");
    let host = &copied["hosts"][0];
    assert_eq!(host["state"], "copied");
    assert_eq!(host["chats"], 7, "{host}");
    assert_eq!(host["agents"].as_array().unwrap().len(), 6, "{host}");

    let found = app.ask(json!({ "find": true, "folders": true }));
    let rows = found["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    assert!(
        rows.iter()
            .all(|row| row["host"] == "The box" && row.get("gone").is_none())
    );
    assert!(rows.iter().all(|row| row["computer"] == "_42ox"));
    let far = rows.iter().find(|row| row["session"] == "far").unwrap();
    assert_eq!(far["repo"], "Box:/srv/shop");
    assert_eq!(far["repo_name"], "shop on The box");
    // What tools answered stays there.
    let copy = app
        .home
        .path()
        .join("copies/host-_42ox/claude/-srv-shop/far.jsonl");
    assert!(!fs::read_to_string(copy).unwrap().contains("hidden output"));

    let open = json!({ "read": { "app": "opencode", "session": "open-1", "computer": "_42ox" } });
    let said = app.ask(open);
    assert_eq!(said["messages"][1]["text"], "Groceries rose.");
    let learned =
        json!({ "gather": { "apps": ["claude"], "projects": ["Box:/srv/shop"] }, "days": 365 });
    let learned = app.ask(learned);
    assert_eq!(
        learned["chats"][0]["lines"],
        json!(["Always use pnpm here"])
    );

    // Only here can one be carried on, and only those here are offered.
    let on =
        app.ask(json!({ "carry_on": { "app": "claude", "session": "far", "computer": "_42ox" } }));
    assert_eq!(on["ok"], false);
    assert_eq!(app.ask(json!({ "list": true }))["rows"], json!([]));

    let gone = app.ask(json!({ "forget": "Box" }));
    assert_eq!(gone["hosts"][0]["state"], "new");
    assert_eq!(app.ask(json!({ "find": true }))["total"], 0);
    assert_eq!(app.copies(), 0);
}

#[test]
fn a_newer_copy_takes_the_place_of_the_one_before() {
    let there = home();
    let mut app = app(there.path());
    app.ask(json!({ "import": "Box" }));
    fs::remove_dir_all(there.path().join(".pi")).unwrap();
    let again = app.ask(json!({ "import": "Box" }));
    assert_eq!(again["hosts"][0]["chats"], 5, "{again}");
    assert_eq!(app.copies(), 1);
}

#[test]
fn a_computer_that_fails_says_why_and_leaves_the_last_copy() {
    let there = home();
    let mut words = command(there.path());
    // Reached while the file is there.
    let up = there.path().join("up");
    fs::write(&up, "").unwrap();
    let script = format!(
        "test -e '{}' || exit 255; exec /bin/sh -c \"$1\"",
        up.display()
    );
    words.extend([script, "x".to_owned()]);
    let mut app = App::new(&words.iter().map(String::as_str).collect::<Vec<_>>());
    app.ask(json!({ "import": "Box" }));
    fs::remove_file(&up).unwrap();
    let failed = app.ask(json!({ "import": "Box" }));
    assert_eq!(failed["ok"], false);
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("can't be reached"),
        "{failed}"
    );
    let host = &app.ask(json!({ "hosts": true }))["hosts"][0];
    assert_eq!(
        (&host["state"], &host["chats"]),
        (&json!("copied"), &json!(6))
    );
    assert!(host["error"].is_string());
    assert_eq!(app.copies(), 1);
}

#[test]
fn a_window_an_agent_wrote_reaches_no_computer() {
    let there = home();
    let mut app = app(there.path());
    for message in [
        json!({ "import": "Box" }),
        json!({ "hosts": true }),
        json!({ "sync": "Box", "on": true }),
        json!({ "forget": "Box" }),
    ] {
        for from in ["window-1/chats-window", "window-1"] {
            let refused = app.asks(from, message.clone());
            assert_eq!(refused["ok"], false, "{from}: {message}");
        }
    }
    assert_eq!(app.copies(), 0);
    let found = app.asks("window-1/chats-window", json!({ "find": true }));
    assert_eq!(found["ok"], true);
}

#[test]
fn two_computers_chats_of_one_id_are_told_apart() {
    let there = home();
    let mut app = app(there.path());
    // The same agent's database here, with a chat that has another's id.
    let from = there.path().join(".local/share/opencode/opencode.db");
    let to = app.home.path().join(".local/share/opencode/opencode.db");
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::copy(from, &to).unwrap();
    let database = rusqlite::Connection::open(&to).unwrap();
    database
        .execute(
            "UPDATE session SET title = 'Had here', directory = '/mine'",
            [],
        )
        .unwrap();
    app.ask(json!({ "import": "Box" }));
    let found = app.ask(json!({ "find": true, "apps": ["opencode"], "folders": true }));
    let rows = found["rows"].as_array().unwrap();
    let mut titles: Vec<_> = rows
        .iter()
        .map(|row| (row["title"].as_str().unwrap(), row["host"].as_str()))
        .collect();
    titles.sort_unstable();
    assert_eq!(titles, [
        ("Had here", None),
        ("Spending by month", Some("The box"))
    ]);
    let on = app.ask(json!({ "carry_on": { "app": "opencode", "session": "open-1" } }));
    assert_eq!(on["ok"], true, "{on}");

    // What was said since in one is not in the other.
    database
        .execute("DELETE FROM part WHERE id = 'p2'", [])
        .unwrap();
    let read = |app: &mut App, computer: Value| {
        let chat = json!({ "app": "opencode", "session": "open-1", "computer": computer });
        app.ask(json!({ "read": chat }))["count"].clone()
    };
    assert_eq!(read(&mut app, Value::Null), 1);
    assert_eq!(read(&mut app, json!("_42ox")), 2);
    let counts = app.ask(json!({ "count": ["opencode:open-1", "opencode@_42ox:open-1"] }));
    assert_eq!(counts["ok"], true, "{counts}");
}

#[test]
fn a_database_that_cannot_be_read_leaves_the_last_copy() {
    let there = home();
    let mut app = app(there.path());
    app.ask(json!({ "import": "Box" }));
    let database = there.path().join(".local/share/opencode/opencode.db");
    fs::write(database, "SQLite format 3\0 but nothing of one").unwrap();
    let failed = app.ask(json!({ "import": "Box" }));
    assert_eq!(failed["ok"], false);
    let why = failed["error"].as_str().unwrap();
    assert!(why.contains("could not be read"), "{why}");
    let found = app.ask(json!({ "find": true }));
    assert_eq!(found["total"], 6);
}

#[test]
fn two_apps_do_not_copy_from_one_computer_at_once() {
    let there = home();
    let mut app = app(there.path());
    app.ask(json!({ "import": "Box" }));
    let copies = app.home.path().join("copies");
    // As another app does while it copies.
    let other = fs::File::open(copies.join("host-_42ox.lock")).unwrap();
    other.try_lock().unwrap();
    for message in [json!({ "import": "Box" }), json!({ "forget": "Box" })] {
        let refused = app.ask(message);
        assert_eq!(refused["ok"], false);
        assert!(refused["error"].as_str().unwrap().contains("being copied"));
    }
    other.unlock().unwrap();
    drop(other);
    assert_eq!(app.ask(json!({ "find": true }))["total"], 6);

    // One that died in the middle of the swap had moved the copy away.
    fs::rename(copies.join("host-_42ox"), copies.join("host-_42ox.old")).unwrap();
    let settings = json!({});
    let found = Elsewhere::new(copies.clone(), &settings);
    assert_eq!(found.hosts()["hosts"][0]["chats"], 6);
    assert!(!copies.join("host-_42ox.old").exists());
}

#[test]
fn only_what_was_said_is_sent() {
    let there = home();
    let part = |kind: &str| json!({ "type": kind, "text": "seen", "thinking": "hidden", "input": "hidden", "content": "hidden" });
    let mixed = json!({ "type": "assistant", "cwd": PROJECT, "message": { "content": [part("thinking"), part("text"), part("tool_use")] } });
    let typed = json!({ "type": "user", "cwd": PROJECT, "message": { "content": "Mind the \u{d7ff} gap" }, "toolUseResult": "hidden" });
    write(
        there.path(),
        ".claude/projects/-srv-shop/mixed.jsonl",
        &format!("{typed}\n{mixed}\n"),
        1,
    );
    let gemini = json!({ "sessionId": "old", "kind": "main", "messages": [
        { "type": "user", "content": "Plan a week" },
        { "type": "gemini", "content": "Monday first.", "toolCalls": ["hidden"], "thoughts": ["hidden"] },
    ] });
    write(
        there.path(),
        ".gemini/tmp/shop/chats/session-1-old.json",
        &gemini.to_string(),
        1,
    );
    // The project was made over a year ago, its chat today.
    write(
        there.path(),
        ".gemini/tmp/shop/.project_root",
        PROJECT,
        400 * 24 * 60,
    );
    let mut app = app(there.path());
    let copied = app.ask(json!({ "import": "Box" }));
    assert_eq!(copied["hosts"][0]["chats"], 8, "{copied}");
    let read = |app: &mut App, agent: &str, session: &str| {
        let chat = json!({ "app": agent, "session": session, "computer": "_42ox" });
        let page = app.ask(json!({ "read": chat }));
        column(&json!({ "rows": page["messages"] }), "text")
    };
    assert_eq!(read(&mut app, "claude", "mixed"), [
        "Mind the \u{d7ff} gap",
        "seen"
    ]);
    assert_eq!(read(&mut app, "gemini", "old"), [
        "Plan a week",
        "Monday first."
    ]);
    let copy = app.home.path().join("copies/host-_42ox");
    for file in [
        "claude/-srv-shop/mixed.jsonl",
        "gemini/shop/chats/session-1-old.json",
    ] {
        let kept = fs::read_to_string(copy.join(file)).unwrap();
        assert!(!kept.contains("hidden"), "{kept}");
    }
}

#[test]
fn words_of_any_language_are_found_in_a_copy() {
    let there = home();
    let line =
        |text: &str| json!({ "type": "user", "cwd": PROJECT, "message": { "content": text } });
    let said = format!("{}\n{}\n", line("Hello"), line("说 你好, déjà vu"));
    write(
        there.path(),
        ".claude/projects/-srv-shop/words.jsonl",
        &said,
        1,
    );
    let mut app = app(there.path());
    app.ask(json!({ "import": "Box" }));
    for words in ["你好", "déjà"] {
        let found = app.ask(json!({ "find": true, "words": words }));
        assert_eq!(column(&found, "session"), ["words"], "{words}");
    }
}

#[test]
fn what_another_app_copied_is_found_at_once() {
    let there = home();
    let (mut mine, mut other) = (app(there.path()), app(there.path()));
    assert_eq!(mine.ask(json!({ "find": true }))["total"], 0);
    other.ask(json!({ "import": "Box" }));
    // The user's apps share one folder.
    fs::rename(
        other.home.path().join("copies"),
        mine.home.path().join("copies"),
    )
    .unwrap();
    assert_eq!(mine.ask(json!({ "find": true }))["total"], 6);
}

#[test]
fn live_sync_catches_up_on_restart_and_can_be_stopped() {
    let there = home();
    let mut app = app(there.path());
    let enable = json!({ "sync": "Box", "on": true });
    assert_eq!(app.ask(enable.clone())["ok"], false);
    app.ask(json!({ "import": "Box" }));
    let enabled = app.ask(enable.clone());
    assert_eq!(enabled["hosts"][0]["sync"], true, "{enabled}");
    let about = app.home.path().join("copies/host-_42ox/about.json");
    let mut metadata: Value = serde_json::from_slice(&fs::read(&about).unwrap()).unwrap();
    metadata["at"] = json!(0);
    fs::write(&about, metadata.to_string()).unwrap();
    let line = json!({ "type": "user", "cwd": PROJECT, "message": { "content": "A later chat" } });
    write(
        there.path(),
        ".claude/projects/-srv-shop/later.jsonl",
        &format!("{line}\n"),
        1,
    );
    app.past = Past::default();
    app.past.home = Some(app.home.path().to_owned());
    app.past.start(&app.host).unwrap();
    let started = Instant::now();
    loop {
        let hosts = app.ask(json!({ "hosts": true }));
        if hosts["hosts"][0]["state"] != "copying" && hosts["hosts"][0]["chats"] == 7 {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "{hosts}");
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(app.copies(), 1);
    let stopped = app.ask(json!({ "sync": "Box", "on": false }));
    assert_eq!(stopped["hosts"][0]["sync"], false);
    assert_eq!(app.copies(), 1);
    app.ask(enable);
    app.ask(json!({ "forget": "Box" }));
    assert!(!app.home.path().join("copies/host-_42ox.sync").exists());
}

#[test]
fn a_new_local_chat_wakes_the_watching_list() {
    let mut app = App::new(&["false"]);
    let dir = app.home.path().join(".claude/projects/-srv-shop");
    let allowed = "window-1/chats-window";
    let request = json!({ "find": true, "watch": true });
    assert_eq!(app.asks("untrusted", request.clone())["ok"], false);
    app.asks(allowed, request);
    fs::create_dir_all(&dir).unwrap();
    let line = json!({ "type": "user", "cwd": PROJECT, "message": { "content": "A later chat" } });
    fs::write(dir.join("new.jsonl"), format!("{line}\n")).unwrap();
    let started = Instant::now();
    while !app.seen.lock().unwrap().iter().any(
        |event| matches!(event, Event::Sent { to, msg, .. } if to == allowed && msg.as_str() == Some("past-changed")),
    ) {
        assert!(started.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(10));
    }
    for event in app.seen.lock().unwrap().iter() {
        match event {
            Event::Published { data, .. } => {
                assert!(data.get("revision").is_none());
                assert!(data.get("copies").is_none());
            },
            Event::Sent { to, msg, .. } if msg.as_str() == Some("past-changed") => {
                assert_eq!(to, allowed)
            },
            _ => {},
        }
    }
    let found = app.ask(json!({ "find": true }));
    assert_eq!(found["rows"][0]["session"], "new");
}

#[test]
fn a_running_reader_adopts_sync_enabled_elsewhere_without_another_request() {
    let there = home();
    let mut app = app(there.path());
    app.ask(json!({ "import": "Box" }));
    let folder = app.home.path().join("copies");
    let about = folder.join("host-_42ox/about.json");
    let mut metadata: Value = serde_json::from_slice(&fs::read(&about).unwrap()).unwrap();
    metadata["at"] = json!(0);
    fs::write(&about, metadata.to_string()).unwrap();
    app.ask(json!({ "hosts": true, "watch": true }));
    let peer = Elsewhere::new(
        folder,
        &json!({"machines":[{"id":"Box","command":command(there.path())}]}),
    );
    write(
        there.path(),
        ".claude/projects/-srv-shop/new.jsonl",
        "{}\n",
        0,
    );
    peer.sync("Box", true).unwrap();
    drop(peer);
    let start = Instant::now();
    loop {
        if let Ok(bytes) = fs::read(&about)
            && serde_json::from_slice::<Value>(&bytes).unwrap()["at"] != 0
        {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10));
        thread::sleep(Duration::from_millis(10));
    }
    assert!(app.seen.lock().unwrap().iter().any(|event|
        matches!(event, Event::Sent { to, msg, .. } if to == "shell" && msg.get("refresh") == Some(&Data::Bool(true)))
    ));
}

#[test]
fn sync_consent_is_specific_to_the_command_even_for_queued_copies() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().to_owned();
    write(
        &folder,
        "host-_42ox/about.json",
        r#"{"id":"Box","at":0}"#,
        0,
    );
    let profile = |program: &str| {
        Elsewhere::new(
            folder.clone(),
            &json!({
                "machines": [{"id":"Box", "command":[program]}]
            }),
        )
    };
    let mut first = profile("missing-program-one");
    let second = profile("missing-program-two");
    fs::write(folder.join("host-_42ox.sync"), []).unwrap();
    assert!(first.schedule().is_empty());
    first.sync("Box", true).unwrap();
    assert_eq!(first.schedule(), [("Box".to_owned(), Duration::ZERO)]);
    assert!(second.schedule().is_empty());
    assert_eq!(second.hosts()["hosts"][0]["sync"], false);
    let queued = first.begin("Box").unwrap();
    second.sync("Box", true).unwrap();
    // Trying to run either nonexistent command would fail.
    queued
        .run(&AtomicBool::new(false), &CopyRequest::Scheduled(0))
        .unwrap();
    assert_eq!(second.schedule(), [("Box".to_owned(), Duration::ZERO)]);
    first.forget("Box").unwrap();
    assert!(!folder.join("host-_42ox.sync").exists());
}

#[test]
fn a_busy_copy_is_retried_soon_unless_a_peer_finishes_first() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path();
    write(folder, "host-_42ox/about.json", r#"{"id":"Box","at":0}"#, 0);
    let mut copies = Elsewhere::new(
        folder.into(),
        &json!({
            "machines": [{"id":"Box", "command":["unused"]}]
        }),
    );
    copies.sync("Box", true).unwrap();
    copies.changes();
    let lock = fs::File::open(folder.join("host-_42ox.lock")).unwrap();
    lock.try_lock().unwrap();
    let result = copies
        .begin("Box")
        .unwrap()
        .run(&AtomicBool::new(false), &CopyRequest::Scheduled(0));
    assert!(matches!(result, Err(CopyError::Busy)));
    copies.ended("Box", &result);
    let retry = copies.schedule()[0].1;
    assert!(!retry.is_zero() && retry <= Duration::from_secs(5));
    assert!(copies.hosts()["hosts"][0]["error"].is_null());
    let metadata = json!({"id":"Box","at":chrono::Utc::now().timestamp_millis()});
    fs::write(folder.join("host-_42ox/about.json"), metadata.to_string()).unwrap();
    drop(lock);
    assert!(copies.changes().0);
    assert!(
        copies.schedule()[0].1.is_zero(),
        "rearm the watch without backoff"
    );
}

#[test]
fn live_sync_sleeps_reuses_transcripts_and_rearms_after_edits() {
    use std::os::unix::fs::MetadataExt;
    let there = home();
    let mut app = app(there.path());
    let copy = app.home.path().join("copies/host-_42ox");
    let original = app.ask(json!({ "import": "Box" }));
    let unchanged = copy.join("claude/-notes/claude-1.jsonl");
    let inode = fs::metadata(&unchanged).unwrap().ino();
    assert_eq!(app.ask(json!({"sync":"Box","on":true}))["ok"], true);
    let about = copy.join("about.json");
    let version = || {
        fs::read(&about)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .map(|v| v["at"].clone())
    };
    // The new about.json is visible before cleanup releases the copy lock.
    // Wait for the same completion state that enables Stop Sync in the UI.
    let mut wait = |previous: &Value| {
        let start = Instant::now();
        loop {
            let hosts = app.ask(json!({ "hosts": true }));
            let host = &hosts["hosts"][0];
            if host["state"] == "copied" && host["at"] != *previous {
                return host["at"].clone();
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "watch did not finish refreshing the snapshot: {hosts}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    };
    let before = &original["hosts"][0]["at"];
    write(
        there.path(),
        ".claude/projects/-notes/unrelated.txt",
        "ignored",
        0,
    );
    thread::sleep(Duration::from_millis(950));
    assert_eq!(version().as_ref(), Some(before));
    let source = ".claude/projects/-notes/live.jsonl";
    let output = copy.join("claude/-notes/live.jsonl");
    let change = |text: &str| {
        let row = json!({"type":"user","cwd":PROJECT,"message":{"content":text}});
        write(there.path(), source, &format!("{row}\n"), 0);
    };
    change("first");
    let added = wait(before);
    assert!(fs::read_to_string(&output).unwrap().contains("first"));
    assert_eq!(fs::metadata(&unchanged).unwrap().ino(), inode);
    change("later");
    let edited = wait(&added);
    assert!(fs::read_to_string(&output).unwrap().contains("later"));
    fs::remove_file(there.path().join(source)).unwrap();
    let removed = wait(&edited);
    assert!(!output.exists());
    let stopped = app.ask(json!({"sync":"Box","on":false}));
    assert_eq!(stopped["ok"], true, "{stopped}");
    change("after stop");
    thread::sleep(Duration::from_millis(950));
    assert_eq!(version(), Some(removed));
    assert!(!output.exists());
}

/// Compare a complete export and a one-file update on identical input.
#[test]
#[ignore = "a timing, run by hand"]
fn live_copy_cost() {
    let there = home();
    let line =
        json!({"type":"user","cwd":PROJECT,"message":{"content":"Project notes ".repeat(50)}});
    let transcript = format!("{line}\n").repeat(50);
    for n in 0..1000 {
        write(
            there.path(),
            &format!(".claude/projects/shop/{n}.jsonl"),
            &transcript,
            0,
        );
    }
    let mut app = app(there.path());
    let start = Instant::now();
    let imported = app.ask(json!({"import":"Box"}));
    assert_eq!(imported["ok"], true);
    println!("full copy: {:?}", start.elapsed());
    let folder = app.home.path().join("copies");
    drop(app.past);
    let mut copies = Elsewhere::new(
        folder,
        &json!({"machines":[{"id":"Box","command":command(there.path())}]}),
    );
    copies.sync("Box", true).unwrap();
    write(
        there.path(),
        ".claude/projects/shop/0.jsonl",
        &transcript,
        0,
    );
    let version = imported["hosts"][0]["at"].as_i64().unwrap();
    let start = Instant::now();
    copies
        .begin("Box")
        .unwrap()
        .run(&AtomicBool::new(false), &CopyRequest::Scheduled(version))
        .unwrap();
    println!("one changed transcript: {:?}", start.elapsed());
}
