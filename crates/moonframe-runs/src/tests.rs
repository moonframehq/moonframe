use {
    super::*,
    moonframe_providers::Event,
    std::sync::{Arc, Mutex},
};

#[test]
fn a_mod_not_among_the_readers_is_told_nothing() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events: moonframe_providers::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let settings = from_json(&json!({ "readers": ["agents"] })).unwrap();
    let host = Handle::new("runs", std::path::Path::new("."), settings, events);
    let mut runs = Runs {
        readers: Mods::from_settings(host.settings(), "readers"),
        inbox: None,
    };
    runs.receive(
        &host,
        "window-1",
        from_json(&json!({ "look": true })).unwrap(),
    );
    let seen = seen.lock().unwrap();
    let [Event::Sent { to, msg, .. }] = &seen[..] else {
        panic!("it answers once");
    };
    assert_eq!(to, "window-1");
    let said = to_json(msg);
    assert!(said["runs"]["error"].is_string() && said["runs"].get("board").is_none());
}

#[test]
fn long_text_goes_in_parts_between_letters() {
    let text = "é".repeat(PART);
    let parts = parts(&text);
    assert!(parts.len() > 1 && parts.iter().all(|part| part.len() <= PART));
    assert_eq!(parts.concat(), text);
}

#[test]
fn a_look_leaves_no_other_window_with_an_old_map() {
    let home = tempfile::tempdir().unwrap();
    let (sent, told) = mpsc::channel();
    let events: moonframe_providers::Events = Arc::new(move |event| {
        if let Event::Sent { msg, origin, .. } = event {
            let _ = sent.send((origin, to_json(&msg)));
        }
    });
    let host = Handle::new("runs", std::path::Path::new("."), Data::Nil, events);
    let (inbox, heard) = mpsc::channel();
    let folder = |name: &str| home.path().join(name);
    let logs = Logs::at(home.path(), folder("claude"), folder("codex"), folder("pi"));
    let changes = inbox.clone();
    let worker = thread::spawn(move || serve(&host, &heard, changes, logs));
    let look = |window: u64| {
        let look = Heard::Look {
            origin: Origin::from(Some(window)),
            from: "agents".to_owned(),
            days: 7,
            talk: false,
        };
        inbox.send(look).unwrap();
    };
    look(1);
    look(2);
    inbox.send(Heard::Changed).unwrap();
    // Before the rest is over: its board has the change, the other's has not.
    look(1);
    let mut stale = Vec::new();
    let mut boards = 0;
    while boards < 3 {
        let (window, said) = told.recv_timeout(Duration::from_secs(10)).unwrap();
        if said.get("runs_stale").is_some() {
            stale.push(window);
        } else {
            boards += 1;
        }
    }
    assert_eq!(stale, [Some(2)]);
    inbox.send(Heard::Stop).unwrap();
    worker.join().unwrap();
}

/// Nobody writes a line, and yet the day moves on.
#[test]
fn a_message_too_old_makes_the_list_stale() {
    let home = tempfile::tempdir().unwrap();
    let folder = |name: &str| home.path().join(name);
    let log = folder("claude/app/s.jsonl");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let at = chrono::DateTime::from_timestamp_millis(now() - 86_400_000 + 3_000).unwrap();
    let line = json!({
        "type": "user", "uuid": "a", "sessionId": "s", "cwd": "/code/app",
        "timestamp": at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "message": { "role": "user", "content": "Is it done?" },
    });
    std::fs::write(&log, format!("{line}\n")).unwrap();
    let (sent, told) = mpsc::channel();
    let events: moonframe_providers::Events = Arc::new(move |event| {
        if let Event::Sent { msg, .. } = event {
            let _ = sent.send(to_json(&msg));
        }
    });
    let host = Handle::new("runs", std::path::Path::new("."), Data::Nil, events);
    let (inbox, heard) = mpsc::channel();
    let logs = Logs::at(home.path(), folder("claude"), folder("codex"), folder("pi"));
    // Nothing it watches is heard here: only time passes.
    let (changes, _unheard) = mpsc::channel();
    let worker = thread::spawn(move || serve(&host, &heard, changes, logs));
    let look = || {
        let look = Heard::Look {
            origin: Origin::from(Some(1)),
            from: "agent-talk".to_owned(),
            days: 1,
            talk: true,
        };
        inbox.send(look).unwrap();
    };
    let next = || told.recv_timeout(Duration::from_secs(10)).unwrap();
    look();
    assert_eq!(next()["runs"]["messages"], 1);
    assert!(next().get("runs_stale").is_some());
    look();
    assert_eq!(next()["runs"]["messages"], 0);
    // With none left there is nothing to wait for.
    let more = told.recv_timeout(Duration::from_secs(2));
    assert_eq!(more, Err(RecvTimeoutError::Timeout));
    inbox.send(Heard::Stop).unwrap();
    worker.join().unwrap();
}
