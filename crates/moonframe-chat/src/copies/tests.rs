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
    moonframe_providers::grant_save("shell/x#1", &to);
    ask(
        "send_copy",
        json!({ "send_copy": "a", "title": "Trip", "from": "Ana", "to": to }),
    )
    .unwrap();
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
    // What it is called does not matter: Simple is to write `.moonpane`.
    let renamed = dir.path().join("trip.moonpane");
    fs::copy(&path, &renamed).unwrap();
    ask("read_copy", json!({ "read_copy": renamed })).unwrap();
    let read = answered(&seen, "read_copy");
    assert_eq!(
        (&read["ok"], &read["title"]),
        (&json!(true), &json!("Trip"))
    );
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
    let unpicked = dir.path().join("unpicked.simple");
    assert!(
        ask(
            "shell",
            "send_copy",
            json!({ "send_copy": "a", "to": unpicked })
        )
        .is_err()
    );
    assert!(!unpicked.exists());
    assert!(ask("shell", "read_copy", json!({ "read_copy": "x.simple" })).is_err());
    let path = dir.path().join("bad.simple");
    fs::write(&path, "not a zip").unwrap();
    ask("shell", "open_copy", json!({ "open_copy": path })).unwrap();
    let answer = answered(&seen, "open_copy");
    assert_eq!(answer["ok"], false);
    assert!(!dir.path().join("kept").exists());
}

#[test]
fn three_windows_keep_their_own_shown_copies_until_unpinned() {
    let dir = tempfile::tempdir().unwrap();
    for id in ["c1", "c2", "c3", "c4"] {
        let folder = dir.path().join("kept").join(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("chat.json"),
            format!(r#"[{{"who":"user","text":"hello {id}"}}]"#),
        )
        .unwrap();
        fs::write(
            folder.join(RECORD),
            format!(r#"{{"title":"{id}","created":1,"opened":2,"window":false}}"#),
        )
        .unwrap();
    }
    let mut copies = Copies::restore(Some(dir.path().join("kept")), None);
    copies.show("c1", Some(1)).unwrap();
    copies.show("c2", Some(2)).unwrap();
    copies.show("c3", Some(3)).unwrap();
    let shared = copies.shared();
    for id in ["c1", "c2", "c3"] {
        let entry = shared
            .as_array()
            .unwrap()
            .iter()
            .find(|copy| copy["id"] == id)
            .unwrap();
        assert_eq!(
            entry["messages"][0]["text"],
            json!(format!("hello {id}")),
            "{shared}"
        );
    }
    // Unpinning window 1 lets c1 drop once more copies are shown, while the
    // windows still displaying c2, c3 and c4 keep theirs.
    copies.unpin(Some(1));
    copies.show("c4", Some(4)).unwrap();
    let shared = copies.shared();
    for id in ["c2", "c3", "c4"] {
        let entry = shared
            .as_array()
            .unwrap()
            .iter()
            .find(|copy| copy["id"] == id)
            .unwrap();
        assert!(entry.get("messages").is_some(), "{id} cleared: {shared}");
    }
}

#[test]
fn concurrent_imports_cannot_exceed_max_kept() {
    let dir = tempfile::tempdir().unwrap();
    let shared = state(dir.path(), &Entries::default());
    let (host, seen) = shared_tests::host("{}", dir.path());
    let to = dir.path().join("trip.simple");
    moonframe_providers::grant_save("shell", &to);
    handle(
        &shared,
        &host,
        ("shell", "shell"),
        "send_copy",
        &json!({ "send_copy": "a", "title": "Trip", "to": to }),
    )
    .unwrap();
    assert_eq!(answered(&seen, "send_copy")["ok"], true);

    {
        let copies = &mut lock(&shared).copies;
        for index in 0..(MAX_KEPT - 1) {
            copies.kept.push(Kept {
                id: format!("k{index}"),
                title: "old".into(),
                from: None,
                created: 1,
                opened: 1,
                window: false,
            });
        }
    }
    // A failed import must release its reservation.
    let bad = dir.path().join("bad.simple");
    fs::write(&bad, "not a zip").unwrap();
    assert!(open(&shared, &bad).is_err());
    assert_eq!(lock(&shared).copies.opening, 0);

    // Concurrent imports at MAX_KEPT - 1 may admit at most one copy.
    let barrier = Arc::new(std::sync::Barrier::new(4));
    let results: Vec<_> = (0..4)
        .map(|_| {
            let shared = shared.clone();
            let path = to.clone();
            let barrier = barrier.clone();
            thread::spawn(move || {
                barrier.wait();
                open(&shared, &path)
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(lock(&shared).copies.kept.len(), MAX_KEPT);
    assert_eq!(lock(&shared).copies.opening, 0);
}

#[test]
fn appending_extension_never_replaces_an_unconfirmed_file() {
    let dir = tempfile::tempdir().unwrap();
    let shared = state(dir.path(), &Entries::default());
    let (host, seen) = shared_tests::host("{}", dir.path());
    let existing = dir.path().join("trip.simple");
    fs::write(&existing, "keep me").unwrap();

    // User confirmed `trip` (without `.simple`), NOT `trip.simple`.
    let picked = dir.path().join("trip");
    moonframe_providers::grant_save("shell/x#1", &picked);
    handle(
        &shared,
        &host,
        ("shell/x#1", "shell"),
        "send_copy",
        &json!({ "send_copy": "a", "title": "Trip", "to": picked }),
    )
    .unwrap();
    let answer = answered(&seen, "send_copy");
    assert_eq!(answer["ok"], false, "{answer}");
    assert_eq!(fs::read_to_string(&existing).unwrap(), "keep me");

    // Picking `trip.simple` directly confirms replacing it.
    moonframe_providers::grant_save("shell/x#1", &existing);
    handle(
        &shared,
        &host,
        ("shell/x#1", "shell"),
        "send_copy",
        &json!({ "send_copy": "a", "title": "Trip", "to": existing }),
    )
    .unwrap();
    let answer = answered(&seen, "send_copy");
    assert_eq!(answer["ok"], true, "{answer}");
    assert!(Copy::read(&existing).is_ok());
}

#[test]
#[ignore = "timing benchmark: cargo test --release -p moonframe-chat publish_cost -- --ignored --nocapture"]
fn publish_cost() {
    let dir = tempfile::tempdir().unwrap();
    let msgs: Vec<Value> = (0..MAX_MESSAGES)
        .map(|i| {
            json!({
                "who": if i % 2 == 0 { "user" } else { "agent" },
                "text": format!("Message {i}: planning a route across Lisbon with stops and notes."),
            })
        })
        .collect();
    let body = serde_json::to_vec(&msgs).unwrap();
    for id in ["c1", "c2", "c3", "c4"] {
        let folder = dir.path().join("kept").join(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("chat.json"), &body).unwrap();
        fs::write(
            folder.join(RECORD),
            format!(r#"{{"title":"{id}","created":1,"opened":2,"window":true}}"#),
        )
        .unwrap();
    }
    let mut copies = Copies::restore(Some(dir.path().join("kept")), None);
    for (win, id) in [(1, "c1"), (2, "c2"), (3, "c3"), (4, "c4")] {
        copies.show(id, Some(win)).unwrap();
    }
    let iterations = 200u32;
    // Uncached: rebuild JSON, count entries, and convert to Data on every publish.
    let started = Instant::now();
    let mut uncached_entries = 0usize;
    for _ in 0..iterations {
        let value = copies.shared();
        uncached_entries = crate::room::values(&value);
        let data = moonframe_providers::from_json(&value).unwrap();
        std::hint::black_box(data);
    }
    let uncached = started.elapsed();

    // Prime cache once, then measure steady-state publishes.
    let _ = copies.shared_data();
    let started = Instant::now();
    let mut cached_entries = 0usize;
    for _ in 0..iterations {
        let (data, entries) = copies.shared_data();
        cached_entries = entries;
        std::hint::black_box(data);
    }
    let cached = started.elapsed();
    assert_eq!(uncached_entries, cached_entries);
    eprintln!(
        "copies publish_cost ({iterations}x, 4 shown x {MAX_MESSAGES} msgs, {cached_entries} entries): \
         uncached={:?}/publish cached={:?}/publish",
        uncached / iterations,
        cached / iterations,
    );
}

#[test]
fn a_closed_window_lets_go_of_its_copy_unless_another_shows_it() {
    let dir = tempfile::tempdir().unwrap();
    for id in ["c1", "c2"] {
        let folder = dir.path().join("kept").join(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("chat.json"), r#"[{"who":"user","text":"hi"}]"#).unwrap();
        fs::write(
            folder.join(RECORD),
            r#"{"title":"Trip","created":1,"opened":2,"window":false}"#,
        )
        .unwrap();
    }
    let mut copies = Copies::restore(Some(dir.path().join("kept")), None);
    copies.show("c1", Some(1)).unwrap();
    copies.show("c1", Some(2)).unwrap();
    copies.show("c2", Some(3)).unwrap();
    // As published, through the cache.
    let said = |copies: &mut Copies| {
        let (data, _) = copies.shared_data();
        let shared = moonframe_providers::to_json(&data);
        let mut said: Vec<String> = shared
            .as_array()
            .unwrap()
            .iter()
            .filter(|copy| copy.get("messages").is_some())
            .map(|copy| copy["id"].as_str().unwrap().to_owned())
            .collect();
        said.sort();
        said
    };
    assert_eq!(said(&mut copies), ["c1", "c2"]);
    // One that showed no copy, and one whose copy is still shown.
    assert!(!copies.closed(Some(9)));
    assert!(!copies.closed(Some(1)));
    assert_eq!(said(&mut copies), ["c1", "c2"]);
    assert!(copies.closed(Some(2)));
    assert_eq!(said(&mut copies), ["c2"]);
    assert!(copies.closed(Some(3)));
    assert!(said(&mut copies).is_empty());
}

#[test]
fn a_debug_export_is_written_only_where_the_user_picked() {
    let dir = tempfile::tempdir().unwrap();
    let shared = state(dir.path(), &Entries::default());
    let (host, seen) = shared_tests::host("{}", dir.path());
    let to = dir.path().join("chat.zip");
    fs::write(&to, "keep me").unwrap();
    let message = json!({ "export": "a", "to": to });
    let ask = || export::start(&shared, &host, ("shell/export#1", "shell"), "a", &message);
    assert_eq!(ask().unwrap_err(), export::NOT_PICKED);
    // What another component picked is not this one's.
    moonframe_providers::grant_save("shell/other#1", &to);
    assert!(ask().is_err());
    assert_eq!(fs::read_to_string(&to).unwrap(), "keep me");
    moonframe_providers::grant_save("shell/export#1", &to);
    ask().unwrap();
    assert_eq!(answered(&seen, "export")["ok"], true);
    assert_ne!(fs::read(&to).unwrap(), b"keep me");
    // Once: the next is asked again.
    assert!(ask().is_err());
}

#[test]
fn a_message_larger_than_max_text_is_clipped_without_hiding_earlier_messages() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("kept/c1");
    fs::create_dir_all(&folder).unwrap();
    let huge = "é".repeat(MAX_TEXT);
    fs::write(
        folder.join("chat.json"),
        serde_json::to_vec(&json!([
            { "who": "user", "text": "Plan a trip" },
            { "who": "agent", "text": huge },
        ]))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        folder.join(RECORD),
        r#"{"title":"Long","created":1,"opened":2,"window":false}"#,
    )
    .unwrap();
    let mut copies = Copies::restore(Some(dir.path().join("kept")), None);
    copies.show("c1", Some(1)).unwrap();
    let shared = copies.shared();
    let messages = shared[0]["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2, "{shared}");
    assert_eq!(messages[0]["text"], json!("Plan a trip"));
    let reply = messages[1]["text"].as_str().unwrap();
    assert!(reply.len() <= MAX_MESSAGE_TEXT);
    assert!(reply.ends_with('…'));
    assert_eq!(shared[0]["earlier"], json!(0));
}

#[cfg(unix)]
#[test]
fn failed_deletion_keeps_the_received_window_registered() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join("kept");
    let folder = kept.join("c1");
    fs::create_dir_all(folder.join("window")).unwrap();
    fs::write(folder.join("window/main.luau"), "return mod {}").unwrap();
    fs::write(
        folder.join(RECORD),
        r#"{ "title": "Trip", "created": 1, "opened": 2, "window": true }"#,
    )
    .unwrap();
    let entries = Entries::default();
    let mut copies = Copies::restore(Some(kept.clone()), Some(entries.clone()));
    assert!(entries.snapshot().contains_key("received:c1"));

    // Make the copy folder and its parent non-writable so removal fails
    // (skip the assertion if running as root where chmod does not block).
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    fs::set_permissions(&kept, fs::Permissions::from_mode(0o555)).unwrap();
    let result = copies.delete("c1");
    fs::set_permissions(&kept, fs::Permissions::from_mode(0o755)).unwrap();
    let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o755));

    if result.is_err() {
        assert!(
            entries.snapshot().contains_key("received:c1"),
            "failed delete must leave received:c1 registered"
        );
        assert_eq!(copies.kept.len(), 1);
    }
}

#[test]
fn what_the_window_shows_from_elsewhere_is_added_to_its_copy() {
    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("window-9");
    fs::create_dir_all(&window).unwrap();
    fs::write(window.join("main.luau"), "return mod {}").unwrap();
    let mut state = Some(json!({ "#shown": { "wants": "board" } }));
    let fill: Fill = |window, state| {
        state["#shown"]["sent"] = json!(window);
        vec!["the diagram other".to_owned()]
    };
    assert_eq!(filled(Some(fill), &window, &mut state), [
        "the diagram other"
    ]);
    assert_eq!(state.unwrap()["#shown"]["sent"], "window-9");
    assert!(filled(Some(fill), &window, &mut None).is_empty());
}
