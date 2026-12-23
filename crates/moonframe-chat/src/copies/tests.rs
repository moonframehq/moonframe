use {
    super::*,
    crate::{Chat, Phase, State, tests as shared_tests},
    herdr_chat_protocol::Transcript,
    std::{
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    },
};

/// What `from` hears for `action`.
fn answered(seen: &shared_tests::Seen, action: &str) -> Value {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let found = shared_tests::replies(seen)
            .into_iter()
            .rev()
            .find(|reply| reply["action"] == action);
        if let Some(found) = found {
            seen.lock().unwrap().clear();
            return found;
        }
        assert!(Instant::now() < until, "no answer to {action}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn state(folder: &Path, entries: &Entries) -> Shared {
    let mut state = State::default();
    let mut chat = Chat::starting("a".into(), "shell".into(), "claude".into(), "/work".into());
    chat.phase = Phase::Live;
    let mut whole = serde_json::to_value(Transcript::new("Claude")).unwrap();
    whole["entries"] = json!([
        { "id": 1, "kind": { "type": "user", "files": 0, "text": "Plan a trip" } },
        { "id": 2, "kind": { "type": "agent", "text": "Start in Lisbon" } },
    ]);
    chat.transcript = Some(serde_json::from_value(whole).unwrap());
    state.chats.push(chat);
    state.copies = Copies::restore(Some(folder.join("kept")), Some(entries.clone()));
    Arc::new(Mutex::new(state))
}

#[test]
fn a_copy_sent_opens_and_stays_until_it_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let entries = Entries::default();
    let shared = state(dir.path(), &entries);
    let (host, seen) = shared_tests::host("{}", dir.path());
    let ask = |action: &'static str, message: Value| {
        handle(&shared, &host, ("shell/x#1", "shell"), action, &message)
    };

    let to = dir.path().join("trip");
    let send = json!({ "send_copy": "a", "title": "Trip", "from": "Ana", "to": to });
    // Only where the user said, and once.
    assert!(ask("send_copy", send.clone()).is_err());
    moonframe_providers::allow_save("shell/x#1", &to);
    ask("send_copy", send.clone()).unwrap();
    assert!(ask("send_copy", send).is_err());
    let sent = answered(&seen, "send_copy");
    assert_eq!(sent["ok"], true, "{sent}");
    let path = sent["path"].as_str().unwrap().to_owned();
    assert!(path.ends_with("trip.simple"), "{path}");

    ask("read_copy", json!({ "read_copy": path, "id": path })).unwrap();
    let read = answered(&seen, "read_copy");
    assert_eq!(
        (&read["title"], &read["from"], &read["messages"]),
        (&json!("Trip"), &json!("Ana"), &json!(2))
    );
    assert_eq!(read["reply"], json!(path));
    // Reading keeps nothing.
    assert_eq!(lock(&shared).copies.shared(), json!([]));

    ask("open_copy", json!({ "open_copy": path })).unwrap();
    let id = answered(&seen, "open_copy")["copy"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(lock(&shared).dirty);
    assert!(lock(&shared).copies.shared()[0].get("messages").is_none());
    ask("show_copy", json!({ "show_copy": id })).unwrap();
    let listed = lock(&shared).copies.shared();
    assert_eq!(listed[0]["messages"][1]["text"], "Start in Lisbon");
    assert_eq!(listed[0]["messages"][0]["who"], "user");

    // The next launch finds it.
    let again = Copies::restore(Some(dir.path().join("kept")), None).shared();
    assert_eq!(
        (&again[0]["id"], &again[0]["title"]),
        (&json!(id), &json!("Trip"))
    );

    assert!(ask("delete_copy", json!({ "delete_copy": "../kept" })).is_err());
    ask("delete_copy", json!({ "delete_copy": id })).unwrap();
    assert_eq!(lock(&shared).copies.shared(), json!([]));
    assert!(!dir.path().join("kept").join(&id).exists());
}

#[test]
fn a_received_window_joins_the_app_confined_and_leaves_with_its_copy() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("kept/c1");
    fs::create_dir_all(folder.join("window")).unwrap();
    fs::write(folder.join("window/main.luau"), "return mod {}").unwrap();
    fs::write(
        folder.join(RECORD),
        r#"{ "title": "Trip", "created": 1, "opened": 2, "window": true }"#,
    )
    .unwrap();
    // One whose opening never finished is no copy.
    fs::create_dir_all(dir.path().join("kept/c2/window")).unwrap();
    let entries = Entries::default();
    let mut copies = Copies::restore(Some(dir.path().join("kept")), Some(entries.clone()));
    let names: Vec<String> = entries.snapshot().into_keys().collect();
    assert_eq!(names, ["received:c1"]);
    copies.delete("c1").unwrap();
    assert!(entries.snapshot().is_empty());
}

#[test]
fn another_mods_chat_and_what_is_no_copy_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let shared = state(dir.path(), &Entries::default());
    let (host, seen) = shared_tests::host("{}", dir.path());
    let ask = |owner: &str, action: &'static str, message: Value| {
        handle(&shared, &host, (owner, owner), action, &message)
    };
    assert!(ask("other", "send_copy", json!({ "send_copy": "a" })).is_err());
    assert!(ask("shell", "send_copy", json!({ "send_copy": "a", "to": "x" })).is_err());
    assert!(ask("shell", "read_copy", json!({ "read_copy": "x.simple" })).is_err());
    let path = dir.path().join("bad.simple");
    fs::write(&path, "not a zip").unwrap();
    ask("shell", "open_copy", json!({ "open_copy": path })).unwrap();
    let answer = answered(&seen, "open_copy");
    assert_eq!(answer["ok"], false);
    assert!(!dir.path().join("kept").exists());
}

/// `count` copies as they are kept, `c0` and on, one message each.
fn kept(folder: &Path, count: usize) {
    for at in 0..count {
        let folder = folder.join(format!("c{at}"));
        fs::create_dir_all(&folder).unwrap();
        let record = json!({ "title": "Trip", "created": 1, "opened": at, "window": false });
        fs::write(folder.join(RECORD), record.to_string()).unwrap();
        let said = json!([{ "who": "user", "text": format!("Said in {at}") }]);
        fs::write(folder.join("chat.json"), said.to_string()).unwrap();
    }
}

#[test]
fn each_window_keeps_the_words_of_the_copy_it_shows() {
    let dir = tempfile::tempdir().unwrap();
    kept(dir.path(), 5);
    let mut copies = Copies::restore(Some(dir.path().to_owned()), None);
    let view = |window: u64| (Origin::from(Some(window)), "shell".to_owned());
    let words = |copies: &Copies| -> Vec<String> {
        let shared = copies.shared();
        let mut ids: Vec<String> = shared
            .as_array()
            .unwrap()
            .iter()
            .filter(|copy| copy.get("messages").is_some())
            .map(|copy| copy["id"].as_str().unwrap().to_owned())
            .collect();
        ids.sort();
        ids
    };
    for window in 0..4 {
        copies.show(view(window), &format!("c{window}")).unwrap();
    }
    assert_eq!(words(&copies), ["c0", "c1", "c2", "c3"]);
    // Another in its place, one shown twice, and a window that closes.
    copies.show(view(0), "c4").unwrap();
    copies.show(view(1), "c2").unwrap();
    assert_eq!(words(&copies), ["c2", "c3", "c4"]);
    copies.closed(view(2).0);
    copies.closed(view(3).0);
    assert_eq!(words(&copies), ["c2", "c4"]);
    copies.delete("c2").unwrap();
    assert_eq!(words(&copies), ["c4"]);
}

#[test]
fn copies_opened_at_once_stay_within_the_most_kept() {
    let dir = tempfile::tempdir().unwrap();
    let shared = state(dir.path(), &Entries::default());
    let (host, seen) = shared_tests::host("{}", dir.path());
    let to = dir.path().join("trip.simple");
    moonframe_providers::allow_save("shell/most", &to);
    let send = json!({ "send_copy": "a", "to": to });
    handle(&shared, &host, ("shell/most", "shell"), "send_copy", &send).unwrap();
    assert_eq!(answered(&seen, "send_copy")["ok"], true);

    // Two places are left, and one that cannot be opened takes none.
    kept(&dir.path().join("kept"), MAX_KEPT - 2);
    lock(&shared).copies = Copies::restore(Some(dir.path().join("kept")), None);
    let bad = dir.path().join("bad.simple");
    fs::write(&bad, "not a zip").unwrap();
    open(&shared, &bad).unwrap_err();
    let start = std::sync::Barrier::new(8);
    let opened = thread::scope(|scope| {
        let each: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    open(&shared, &to).is_ok()
                })
            })
            .collect();
        each.into_iter()
            .map(|one| one.join().unwrap())
            .filter(|ok| *ok)
            .count()
    });
    assert_eq!(opened, 2);
    let copies = &lock(&shared).copies;
    assert_eq!((copies.kept.len(), copies.opening), (MAX_KEPT, 0));
}
