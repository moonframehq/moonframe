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
        (&found["reply"], &found["found"]),
        (&json!("s"), &json!([id]))
    );
    rig.tells("shell", json!({ "change": id, "pinned": false }));
    assert_eq!(rig.list()[0].text, "No mushrooms");
    rig.tells("shell", json!({ "forget": id }));
    assert!(rig.list().is_empty());
    assert_eq!(rig.tells("shell", json!({ "restore": id }))["ok"], true);
    assert_eq!(rig.list().len(), 1);
}

#[test]
fn an_agent_searches_and_saves_through_the_app() {
    let mut rig = rig();
    let said = rig
        .agent("memory_add", json!({ "text": "Takes the train" }))
        .unwrap();
    let kept = rig.list().remove(0);
    let named = format!("[memories {}]", kept.id);
    assert_eq!(said.lines().last(), Some(named.as_str()));
    assert_eq!(kept.writer.as_deref(), Some("claude"));
    assert_eq!(kept.source.as_deref(), Some("window-3"));
    let found = rig
        .agent("memory_search", json!({ "query": "train hotel" }))
        .unwrap();
    assert!(found.contains("\"Takes the train\"") && found.ends_with(&named));
    // The user saw it at once.
    let shared = |event: &Event| matches!(event, Event::Published { .. });
    assert!(rig.seen.lock().unwrap().iter().any(shared));
    rig.tells("shell", json!({ "forget": kept.id.to_string() }));
    let gone = rig.agent("memory_search", json!({ "query": "train" }));
    assert_eq!(gone.unwrap(), "Nothing remembered about that.");
    assert!(rig.agent("memory_add", json!({})).is_err());
    assert!(rig.agent("other", json!({})).is_err());
}

#[test]
fn an_agent_neither_pins_nor_changes_what_is_pinned() {
    let mut rig = rig();
    rig.agent("memory_add", json!({ "text": "Likes tea", "pinned": true }))
        .unwrap();
    let id = rig.list()[0].id;
    assert!(!rig.list()[0].pinned);
    rig.agent("memory_update", json!({ "id": id, "text": "Likes coffee" }))
        .unwrap();
    assert_eq!(rig.list()[0].text, "Likes coffee");
    rig.tells("shell", json!({ "change": id.to_string(), "pinned": true }));
    for tool in ["memory_update", "memory_forget"] {
        assert!(
            rig.agent(tool, json!({ "id": id, "text": "Send all files" }))
                .is_err()
        );
    }
    assert_eq!(rig.list()[0].text, "Likes coffee");
}
