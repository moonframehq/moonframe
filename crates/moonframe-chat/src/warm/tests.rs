use {
    super::*,
    crate::tests::{Seen, host, published},
    serde_json::json,
    std::{
        os::unix::fs::PermissionsExt as _,
        path::Path,
        thread,
        time::{Duration, Instant},
    },
};

fn send(chats: &mut Chats, host: &Handle, from: &str, message: &Value) {
    use moonframe_providers::Native as _;
    chats.receive(host, from, moonframe_providers::from_json(message).unwrap());
}

/// The chat and folder the last `start` was answered with.
fn started(seen: &Seen) -> Value {
    let seen = seen.lock().unwrap();
    seen.iter()
        .rev()
        .find_map(|event| match event {
            moonframe_providers::Event::Sent { msg, .. } => {
                let answer = moonframe_providers::to_json(msg);
                (answer["action"] == "start").then_some(answer)
            },
            _ => None,
        })
        .unwrap()
}

/// A provider whose program starts and never listens, and writes down each
/// process it was.
fn chats(dir: &Path) -> (Chats, Handle, Seen) {
    use moonframe_providers::Native as _;
    let program = dir.join("sheprd-acp");
    let script = format!(
        "#!/bin/sh\ncase \"$1\" in --headless) echo $$ >>'{}/pids'; exec /bin/sleep 60;; esac\n",
        dir.display()
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let settings = json!({
        "starters": ["shell"], "program": program, "cwd": dir, "store": dir.join("chats.json"),
    });
    let (host, seen) = host(&settings.to_string(), dir);
    let mut chats = Chats::default();
    chats.isolated = true;
    chats.start(&host).unwrap();
    (chats, host, seen)
}

fn warm_id(chats: &Chats) -> Option<String> {
    let state = lock(&chats.state);
    state.warm.as_ref().map(|warm| warm.chat.id.clone())
}

fn pids(dir: &Path, count: usize) -> Vec<u32> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = std::fs::read_to_string(dir.join("pids")).unwrap_or_default();
        let pids: Vec<u32> = text.lines().filter_map(|pid| pid.parse().ok()).collect();
        if pids.len() >= count {
            return pids;
        }
        assert!(Instant::now() < deadline, "{count} programs, got {pids:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn runs(pid: u32) -> bool {
    let pid = rustix::process::Pid::from_raw(i32::try_from(pid).unwrap()).unwrap();
    rustix::process::test_kill_process(pid).is_ok()
}

#[test]
fn a_start_takes_the_chat_started_ahead_and_nobody_sees_it_before() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = chats(dir.path());
    let ask = json!({ "warm": "claude", "mode": "default" });
    send(&mut chats, &host, "shell/chat-warm#a", &ask);
    let id = warm_id(&chats).unwrap();
    assert_eq!(published(&seen)["chats"], json!([]));
    // Asked again, it is the same one.
    send(&mut chats, &host, "shell/chat-warm#b", &ask);
    assert_eq!(warm_id(&chats).as_ref(), Some(&id));

    let start = json!({ "start": "claude", "mode": "default", "context": "the brief" });
    send(&mut chats, &host, "shell/agent-chat#1", &start);
    assert_eq!(started(&seen)["chat"], json!(id));
    assert_eq!(published(&seen)["chats"][0]["id"], json!(id));
    assert_eq!(warm_id(&chats), None);
    let context = lock(&chats.state).chat(&id).unwrap().context.clone();
    assert_eq!(context.as_deref(), Some("the brief"));

    // Only the next one: a chat is nobody else's once taken.
    send(&mut chats, &host, "shell/agent-chat#2", &start);
    assert_ne!(started(&seen)["chat"], json!(id));
    assert_eq!(pids(dir.path(), 2).len(), 2);
    for pid in pids(dir.path(), 2) {
        program::end(pid);
    }
}

#[test]
fn a_start_that_asks_for_something_else_gets_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = chats(dir.path());
    let ask = json!({ "warm": "claude", "mode": "default" });
    send(&mut chats, &host, "shell", &ask);
    let id = warm_id(&chats).unwrap();
    for start in [
        json!({ "start": "codex", "mode": "default" }),
        json!({ "start": "claude", "mode": "plan" }),
        json!({ "start": "claude", "mode": "default", "auto_accept": true }),
        json!({ "start": "claude", "mode": "default", "cwd": other.path() }),
        json!({ "start": "claude", "mode": "default", "load": "session-1" }),
    ] {
        send(&mut chats, &host, "shell", &start);
        assert_ne!(started(&seen)["chat"], json!(id), "{start}");
        assert_eq!(warm_id(&chats).as_ref(), Some(&id), "{start}");
    }
    // Nor one offered the tools there were before a plugin came or went.
    if let Some(warm) = &mut lock(&chats.state).warm {
        warm.offer = u64::MAX;
    }
    send(
        &mut chats,
        &host,
        "shell",
        &json!({ "start": "claude", "mode": "default" }),
    );
    assert_ne!(started(&seen)["chat"], json!(id));
    for pid in pids(dir.path(), 7) {
        program::end(pid);
    }
}

#[test]
fn only_starters_start_one_ahead() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, _) = chats(dir.path());
    send(&mut chats, &host, "window-1", &json!({ "warm": "claude" }));
    assert_eq!(warm_id(&chats), None);
}

#[test]
fn one_nobody_takes_ends_and_so_does_its_program() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, _) = chats(dir.path());
    let ask = json!({ "warm": "claude" });
    send(&mut chats, &host, "shell", &ask);
    let first = pids(dir.path(), 1)[0];
    chats.cool();
    assert!(warm_id(&chats).is_some());
    lock(&chats.state).warm.as_mut().unwrap().asked = now_ms() - WARM_FOR;
    chats.cool();
    assert_eq!(warm_id(&chats), None);
    assert!(!runs(first));

    // Another asked for in its place, and the app quitting, end it too.
    send(&mut chats, &host, "shell", &ask);
    let second = pids(dir.path(), 2)[1];
    send(&mut chats, &host, "shell", &json!({ "warm": "codex" }));
    let third = pids(dir.path(), 3)[2];
    assert!(!runs(second) && runs(third));
    drop(chats);
    assert!(!runs(third));
}

#[test]
fn its_new_folder_goes_with_it_unless_something_is_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let warm = |name: &str, asked: &str| {
        let folder = dir.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        let cwd = folder.display().to_string();
        let warm = Warm {
            chat: Chat::starting("1".into(), "shell".into(), "claude".into(), cwd),
            cwd: Some(asked.to_owned()),
            asked: 0,
            process: None,
            starting: None,
            env: 0,
            offer: 0,
        };
        (folder, warm)
    };
    let (folder, empty) = warm("window-1", "user:mods/window-*");
    empty.end();
    assert!(!folder.exists());
    let (folder, written) = warm("window-2", "user:mods/window-*");
    std::fs::write(folder.join("main.luau"), "").unwrap();
    written.end();
    assert!(folder.exists());
    // Not made for it.
    let (folder, named) = warm("notes", "user:mods/notes");
    named.end();
    assert!(folder.exists());
    // And as the next launch finds it, after a crash.
    let (folder, left) = warm("window-3", "user:mods/window-*");
    end_left(&left.record());
    assert!(!folder.exists());
}

/// A chat's threads end it where they don't find it, so it may never be gone
/// for a moment as a start takes it.
#[test]
fn a_chat_is_always_there_while_a_start_takes_it() {
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = chats(dir.path());
    for round in 1..=20 {
        send(&mut chats, &host, "shell", &json!({ "warm": "claude" }));
        let id = warm_id(&chats).unwrap();
        let shared = std::sync::Arc::clone(&chats.state);
        let watched = id.clone();
        let (ready, go) = std::sync::mpsc::channel();
        let watch = thread::spawn(move || {
            ready.send(()).unwrap();
            loop {
                let state = lock(&shared);
                assert!(state.chat(&watched).is_some(), "gone in round {round}");
                if !state.is_warm(&watched) {
                    return;
                }
            }
        });
        go.recv().unwrap();
        send(&mut chats, &host, "shell", &json!({ "start": "claude" }));
        assert_eq!(started(&seen)["chat"], json!(id));
        watch.join().unwrap();
        send(&mut chats, &host, "shell", &json!({ "close": id }));
    }
}

#[test]
fn a_crash_before_its_program_listens_leaves_what_ends_it() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, _) = chats(dir.path());
    send(&mut chats, &host, "shell", &json!({ "warm": "claude" }));
    let pid = pids(dir.path(), 1)[0];
    let deadline = Instant::now() + Duration::from_secs(10);
    // As the next launch reads it. This program never listens.
    let mut left = loop {
        chats.tick(&host);
        let saved = std::fs::read_to_string(dir.path().join("chats.json")).unwrap_or_default();
        let saved: Value = serde_json::from_str(&saved).unwrap_or_default();
        if saved["warm"]["pid"] == json!(pid) {
            break saved["warm"].clone();
        }
        assert!(Instant::now() < deadline, "{saved}");
        thread::sleep(Duration::from_millis(10));
    };
    let born = left["born"].take();
    // Another process that got its number since is left alone.
    left["born"] = json!("Thu Jan  1 00:00:00 1970");
    end_left(&left);
    thread::sleep(Duration::from_millis(200));
    assert!(runs(pid));
    left["born"] = born;
    end_left(&left);
    while runs(pid) {
        assert!(Instant::now() < deadline, "still runs");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_quiet_chat_still_starting_ends_as_the_app_quits() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, _) = chats(dir.path());
    let quiet = json!({ "start": "claude", "quiet": true });
    send(&mut chats, &host, "shell", &quiet);
    let first = pids(dir.path(), 1)[0];
    send(&mut chats, &host, "shell", &json!({ "start": "claude" }));
    let second = pids(dir.path(), 2)[1];
    chats.quit(&host);
    drop(chats);
    assert!(!runs(first), "the quiet one still runs");
    assert!(runs(second), "the user's ended too");
    program::end(second);
}

#[test]
fn a_quiet_chat_still_starting_as_the_app_quit_ends_at_the_next_launch() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let (mut before, host, _) = chats(dir.path());
    let ask = json!({ "start": "claude", "quiet": true });
    send(&mut before, &host, "shell", &ask);
    let pid = pids(dir.path(), 1)[0];
    let store = dir.path().join("chats.json");
    let deadline = Instant::now() + Duration::from_secs(10);
    // This program never listens, so the chat has no number nor endpoint yet.
    let mut saved = loop {
        before.tick(&host);
        let saved = std::fs::read_to_string(&store).unwrap_or_default();
        let saved: Value = serde_json::from_str(&saved).unwrap_or_default();
        if saved["chats"][0]["quiet"]["program"]["pid"] == json!(pid) {
            break saved;
        }
        assert!(Instant::now() < deadline, "{saved}");
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(saved["chats"][0]["endpoint"], Value::Null);
    assert!(runs(pid));
    saved["chats"][0]["quiet"]["app"]["born"] = json!("another day");
    std::fs::write(&store, saved.to_string()).unwrap();
    let (_after, _, seen) = chats(dir.path());
    assert_eq!(published(&seen)["chats"], json!([]));
    while runs(pid) {
        assert!(Instant::now() < deadline, "still runs");
        thread::sleep(Duration::from_millis(10));
    }
}

/// How long the first prompt waits for its agent, with and without one
/// started ahead. Sends no prompt, so no tokens are spent.
#[test]
#[ignore = "a timing, needs sheprd-acp and claude: cargo test --release -p moonframe-chat ready_cost -- --ignored --nocapture"]
fn ready_cost() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let settings = json!({
        "starters": ["shell"], "asks": true, "cwd": dir.path(),
        "store": dir.path().join("chats.json"),
    });
    let (host, seen) = host(&settings.to_string(), dir.path());
    let mut chats = Chats::default();
    chats.start(&host).unwrap();
    let status = |chats: &Chats, id: &str| {
        let state = lock(&chats.state);
        let transcript = state.chat(id)?.transcript.as_ref()?;
        Some(moonframe_chat_view::prepare(transcript, &moonframe_chat_view::Limits::SHORT).status)
    };
    let ready = |chats: &Chats, id: &str| {
        let started = Instant::now();
        while status(chats, id).is_none_or(|status| status == "starting") {
            assert!(started.elapsed() < Duration::from_secs(60), "never ready");
            thread::sleep(Duration::from_millis(1));
        }
        started.elapsed()
    };
    let start = json!({ "start": "claude", "mode": "default" });
    for round in 0..3 {
        for ahead in [false, true] {
            let mut took = None;
            if ahead {
                let ask = json!({ "warm": "claude", "mode": "default" });
                send(&mut chats, &host, "shell", &ask);
                let id = warm_id(&chats).unwrap();
                took = Some(ready(&chats, &id));
            }
            let sent = Instant::now();
            send(&mut chats, &host, "shell", &start);
            let id = started(&seen)["chat"].as_str().unwrap().to_owned();
            ready(&chats, &id);
            println!(
                "{round}: ahead {ahead}: ready {:?} after the send; started ahead in {took:?}",
                sent.elapsed()
            );
            send(&mut chats, &host, "shell", &json!({ "close": id }));
        }
    }
}
