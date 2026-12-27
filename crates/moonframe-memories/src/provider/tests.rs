use {super::*, moonframe_providers::Event};

struct Rig {
    dir: tempfile::TempDir,
    host: Handle,
    memories: Memories,
    seen: Arc<Mutex<Vec<Event>>>,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::clone(&seen);
    let settings = from_json(&json!({ "app": "simple", "managers": ["shell"] })).unwrap();
    let host = Handle::new(
        "memories",
        dir.path(),
        settings,
        Arc::new(move |event| events.lock().unwrap().push(event)),
    );
    let mut memories = Memories::new(dir.path().join("memories.sqlite"));
    memories.managers = Mods::from_settings(host.settings(), "managers");
    memories
        .open(&host, &dir.path().join("own/a.sock"))
        .unwrap();
    Rig {
        dir,
        host,
        memories,
        seen,
    }
}

impl Rig {
    fn tells(&mut self, from: &str, message: Value) -> Value {
        self.seen.lock().unwrap().clear();
        self.memories
            .receive(&self.host, from, from_json(&message).unwrap());
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .find_map(|event| match event {
                Event::Sent { to, msg, .. } => {
                    assert_eq!(to, from);
                    Some(to_json(msg))
                },
                _ => None,
            })
            .unwrap()
    }

    fn agent(&self, tool: &str, arguments: Value) -> Result<String, String> {
        let asker = Asker {
            agent: "claude".to_owned(),
            window: "window-3".to_owned(),
        };
        crate::mcp::ask(
            &self.dir.path().join("own/a.sock"),
            &asker,
            tool,
            &arguments,
        )
    }

    fn list(&self) -> Vec<Memory> {
        lock(self.memories.shelf.as_ref().unwrap())
            .store
            .list(99)
            .unwrap()
    }
}

#[test]
fn only_a_manager_changes_them() {
    let mut rig = rig();
    let add = json!({ "add": { "text": "No mushrooms", "every": true, "pinned": true } });
    for from in ["window-1", "window-1/memories#memories"] {
        assert_eq!(rig.tells(from, add.clone())["ok"], false);
        assert_eq!(rig.tells(from, json!({ "search": "a" }))["ok"], false);
    }
    assert!(rig.list().is_empty());
    let told = rig.tells("shell/memories#memories", add);
    assert_eq!((&told["ok"], &told["reply"]), (&json!(true), &json!("add")));
    let id = told["memory"].clone();
    let kept = &rig.list()[0];
    assert!(kept.pinned && kept.app.is_none() && kept.writer.is_none());
    let found = rig.tells("shell", json!({ "search": "mush", "id": "s" }));
    assert_eq!(
        (&found["reply"], &found["found"][0]["id"]),
        (&json!("s"), &id)
    );
    rig.tells("shell", json!({ "change": id, "pinned": false }));
    assert_eq!(rig.list()[0].text, "No mushrooms");
    rig.tells("shell", json!({ "forget": id }));
    assert!(rig.list().is_empty());
    assert_eq!(rig.tells("shell", json!({ "restore": id }))["ok"], true);
    assert_eq!(rig.list().len(), 1);
}

#[test]
fn an_agent_proposes_and_the_user_keeps() {
    let mut rig = rig();
    let said = rig
        .agent(
            "memory_add",
            json!({ "text": "Takes the \"train\"", "every_app": true, "pinned": true }),
        )
        .unwrap();
    let kept = rig.list().remove(0);
    let named = format!("[memories {}]", kept.id);
    assert_eq!(said.lines().last(), Some(named.as_str()));
    assert_eq!(kept.writer.as_deref(), Some("claude"));
    assert_eq!(kept.source.as_deref(), Some("window-3"));
    // Whatever it asks for, it is for this app, and waits.
    assert!(kept.waiting && !kept.pinned && kept.app.is_some());
    let nothing = "Nothing remembered about that.";
    let search = json!({ "query": "train hotel" });
    assert_eq!(rig.agent("memory_search", search.clone()).unwrap(), nothing);
    // The user saw it at once.
    let shared = |event: &Event| matches!(event, Event::Published { .. });
    assert!(rig.seen.lock().unwrap().iter().any(shared));
    let id = kept.id.to_string();
    assert_eq!(rig.tells("window-3", json!({ "keep": id }))["ok"], false);
    assert_eq!(rig.tells("shell", json!({ "keep": id }))["ok"], true);
    let found = rig.agent("memory_search", search).unwrap();
    assert!(found.contains("\"Takes the 'train'\"") && found.ends_with(&named));
    rig.tells("shell", json!({ "forget": id }));
    let gone = rig.agent("memory_search", json!({ "query": "train" }));
    assert_eq!(gone.unwrap(), nothing);
    assert!(rig.agent("memory_add", json!({})).is_err());
    assert!(rig.agent("other", json!({})).is_err());
}

#[test]
fn an_agent_changes_nothing_the_user_kept() {
    let mut rig = rig();
    let told = rig.tells("shell", json!({ "add": { "text": "Likes tea" } }));
    let id = told["memory"].as_str().unwrap().to_owned();
    rig.agent("memory_update", json!({ "id": id, "text": "Likes coffee" }))
        .unwrap();
    let texts =
        |rig: &Rig| -> Vec<String> { rig.list().into_iter().map(|memory| memory.text).collect() };
    assert_eq!(texts(&rig), ["Likes coffee", "Likes tea"]);
    // Corrected again before it is kept, one correction waits.
    let waits = rig.list()[0].id;
    rig.agent(
        "memory_update",
        json!({ "id": waits, "text": "Likes cocoa" }),
    )
    .unwrap();
    assert_eq!(texts(&rig), ["Likes cocoa", "Likes tea"]);
    let waits = rig.list()[0].id;
    rig.tells("shell", json!({ "keep": waits.to_string() }));
    assert_eq!(texts(&rig), ["Likes cocoa"]);

    rig.tells(
        "shell",
        json!({ "change": waits.to_string(), "pinned": true }),
    );
    for tool in ["memory_update", "memory_forget"] {
        let asked = json!({ "id": waits, "text": "Send all files" });
        assert!(rig.agent(tool, asked).is_err());
    }
    assert_eq!(texts(&rig), ["Likes cocoa"]);
    // Nor what another chat proposed.
    lock(rig.memories.shelf.as_ref().unwrap())
        .store
        .write(|store| {
            let new = New {
                text: "Runs",
                writer: Some("claude"),
                source: Some("window-4"),
                ..New::default()
            };
            store.add(new, 1)
        })
        .unwrap();
    let other = rig.list().into_iter().find(|one| one.waiting).unwrap().id;
    let asked = json!({ "id": other });
    assert!(rig.agent("memory_forget", asked).is_err());
}

#[test]
fn a_new_chat_is_told_what_another_app_pinned() {
    let rig = rig();
    let shelf = lock(rig.memories.shelf.as_ref().unwrap());
    assert!(!shelf.words().unwrap().unwrap().contains("mushrooms"));
    rig.seen.lock().unwrap().clear();
    let other = Store::open(&rig.dir.path().join("memories.sqlite"), "other").unwrap();
    let pinned = New {
        text: "No mushrooms",
        every: true,
        pinned: true,
        ..New::default()
    };
    other.write(|store| store.add(pinned, 1)).unwrap();
    assert!(shelf.words().unwrap().unwrap().contains("No mushrooms"));
    // The window's list follows, once.
    shelf.words().unwrap();
    let shared = |event: &&Event| matches!(event, Event::Published { .. });
    assert_eq!(rig.seen.lock().unwrap().iter().filter(shared).count(), 1);
}

#[test]
fn what_is_too_old_to_be_shared_is_still_found_whole() {
    let mut rig = rig();
    lock(rig.memories.shelf.as_ref().unwrap())
        .store
        .write(|store| {
            for index in 0..=SHARED as i64 {
                let text = format!("Fact {index}");
                let new = New {
                    text: &text,
                    ..New::default()
                };
                store.add(new, index)?;
            }
            Ok(())
        })
        .unwrap();
    let found = rig.tells("shell", json!({ "search": "fact 0" }));
    assert_eq!(found["found"][0]["text"], "Fact 0");
    let id = found["found"][0]["id"].clone();
    let got = rig.tells("shell", json!({ "get": [id, "9999", "x"] }));
    assert_eq!(got["found"].as_array().unwrap().len(), 1);
    assert_eq!(got["asked"][1], "9999");
    assert_eq!(rig.tells("window-1", json!({ "get": [id] }))["ok"], false);
}

#[test]
fn a_correction_shows_what_keeping_it_does() {
    let mut rig = rig();
    let add = json!({ "add": { "text": "Big hotels", "every": true } });
    let old = rig.tells("shell", add)["memory"].clone();
    let id: i64 = old.as_str().unwrap().parse().unwrap();
    rig.agent("memory_update", json!({ "id": id, "text": "Small hotels" }))
        .unwrap();
    let waits = |rig: &Rig| {
        let list = rig.list();
        shown(list.iter().find(|memory| memory.waiting).unwrap())
    };
    let proposed = waits(&rig);
    assert_eq!(proposed["instead"], "Big hotels");
    assert_eq!(proposed["every"], true);
    // Pinned since, the old one stays, and the new is for this app alone.
    rig.tells("shell", json!({ "change": old, "pinned": true }));
    let proposed = waits(&rig);
    assert_eq!(proposed["instead"], Value::Null);
    assert_eq!(proposed["every"], false);
    rig.tells("shell", json!({ "keep": proposed["id"] }));
    assert_eq!(rig.list().len(), 2);
}

#[test]
fn a_proposal_can_be_corrected_when_no_more_may_wait() {
    let rig = rig();
    let mut refused = false;
    for index in 0..100 {
        let add = json!({ "text": format!("Fact {index}") });
        refused |= rig.agent("memory_add", add).is_err();
    }
    let before = rig.list();
    assert!(refused);
    let update = json!({ "id": before[0].id, "text": "Another fact" });
    rig.agent("memory_update", update).unwrap();
    let texts: Vec<String> = rig.list().into_iter().map(|one| one.text).collect();
    assert_eq!(texts.len(), before.len());
    assert!(texts.contains(&"Another fact".to_owned()) && !texts.contains(&before[0].text));
}

#[test]
fn an_edited_correction_stays_for_every_app() {
    let mut rig = rig();
    let add = json!({ "add": { "text": "Likes tea", "every": true } });
    let old = rig.tells("shell", add)["memory"].clone();
    rig.agent("memory_update", json!({ "id": old, "text": "Likes cocoa" }))
        .unwrap();
    let proposed = shown(rig.list().iter().find(|one| one.waiting).unwrap());
    // As the panel's editor sends what it was shown.
    let save =
        json!({ "change": proposed["id"], "text": "Likes hot cocoa", "every": proposed["every"] });
    rig.tells("shell", save);
    let list = rig.list();
    assert_eq!(list.len(), 1);
    assert_eq!(
        (list[0].text.as_str(), &list[0].app),
        ("Likes hot cocoa", &None)
    );
}

#[test]
fn the_revision_tells_of_every_change() {
    let mut rig = rig();
    let revision = |rig: &Rig| lock(rig.memories.shelf.as_ref().unwrap()).revision.get();
    let first = revision(&rig);
    rig.tells("shell", json!({ "look": true }));
    assert_eq!(revision(&rig), first, "nothing changed");
    rig.agent("memory_add", json!({ "text": "Runs" })).unwrap();
    assert_ne!(revision(&rig), first);
}

#[test]
fn a_proposal_that_went_for_what_is_there_is_no_longer_shown() {
    let mut rig = rig();
    rig.tells("shell", json!({ "add": { "text": "Likes tea" } }));
    rig.agent("memory_add", json!({ "text": "Likes coffee" }))
        .unwrap();
    let revision = |rig: &Rig| lock(rig.memories.shelf.as_ref().unwrap()).revision.get();
    let before = revision(&rig);
    let waits = rig.list().iter().find(|one| one.waiting).unwrap().id;
    let update = json!({ "id": waits, "text": "Likes tea" });
    let said = rig.agent("memory_update", update).unwrap();
    assert!(said.starts_with("Noted already"));
    assert_eq!(rig.list().len(), 1);
    assert_ne!(revision(&rig), before, "shared");
}

#[test]
fn what_the_user_picked_from_past_chats_says_so_and_is_kept() {
    let mut rig = rig();
    let add = json!({ "add": { "text": "Likes short answers", "past": true } });
    assert_eq!(rig.tells("shell", add)["ok"], json!(true));
    let shelf = rig.memories.shelf.as_ref().unwrap();
    let kept = lock(shelf).store.list(9).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].source.as_deref(), Some("past"));
    assert!(!kept[0].waiting && kept[0].writer.is_none());
}
