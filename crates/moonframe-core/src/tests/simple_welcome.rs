//! What a new user of Simple sees: the welcome with its examples, an agent to
//! install only once something is sent, and one hint at their first window.
use {
    super::*,
    crate::{
        AppLayer, Request, Room, Roots, SHELL, WindowState,
        view_access::{Acting, ViewAct},
    },
    serde_json::{Value, json},
};

const TALK: &str = "shell/agent-chat#talk-1";
const WELCOME: &str = "shell/agent-chat#talk-1/simple-welcome#welcome";
const SETUP: &str = "shell/agent-chat#talk-1/agent-setup#setup";
const HINT: &str = "shell/agent-chat#talk-1/window-hint#window-hint";
const HINTS: &str = "This window is yours";

fn data(value: &Value) -> Data {
    match value {
        Value::Null => Data::Nil,
        Value::Bool(value) => (*value).into(),
        Value::Number(number) => number
            .as_i64()
            .map_or_else(|| Data::Number(number.as_f64().unwrap()), Data::Integer),
        Value::String(text) => text.as_str().into(),
        Value::Array(list) => Data::List(list.iter().map(data).collect()),
        Value::Object(map) => Data::map(map.iter().map(|(key, value)| (key.clone(), data(value)))),
    }
}

/// This checkout, or for [`onboarding_cost`] another one to compare it with.
fn repo() -> PathBuf {
    std::env::var_os("MOONFRAME_SIMPLE_REPO").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from,
    )
}

fn launch(user: &Path, memory: &Memory) -> Workspace {
    let root = repo();
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(app),
        None,
        user.to_owned(),
    );
    Workspace::open_with(roots, false, Some(Box::new(memory.clone())))
}

/// The examples Simple ships, as the provider lists them.
fn examples() -> Value {
    let mut list = Vec::new();
    for entry in fs::read_dir(repo().join("apps/simple/examples")).unwrap() {
        let path = entry.unwrap().path();
        let Ok(about) = fs::read(path.join("example.json")) else {
            continue;
        };
        let mut example: Value = serde_json::from_slice(&about).unwrap();
        example["id"] = path.file_name().unwrap().to_str().unwrap().into();
        example["unread"] = true.into();
        list.push(example);
    }
    json!({ "hidden": false, "unread": list.len(), "list": list })
}

/// `app.chat`, with `rest` over what a new user has.
fn publish(ws: &mut Workspace, rest: Value) {
    let mut service = json!({
        "available": true, "default": "claude", "agents": ["claude"], "cwd": "/mods",
        "chats": [], "hosts": [], "examples": examples(),
        "setup": { "looked": "ready", "looking": false, "installable": ["claude"] },
    });
    for (key, value) in rest.as_object().unwrap() {
        service[key] = value.clone();
    }
    ws.set_host("chat", data(&service));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn drawn(ws: &Workspace, slot: &str) -> String {
    ws.slot(slot)
        .and_then(|slot| slot.view())
        .map_or_else(String::new, |view| format!("{view:?}"))
}

fn shell_state(ws: &Workspace, key: &str) -> Option<Data> {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    state.get(key).cloned()
}

/// Clicks what is called `label` in `slot`.
fn press(ws: &mut Workspace, slot: &str, label: &str) {
    let tree = ws.view_tree(slot, &|_| true, &|_, _| None).unwrap();
    let found = tree.nodes.iter().find(|node| node.name.contains(label));
    let found = found.unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
    let acting = ws.view_act(slot, &|_| true, &found.reference, &ViewAct::Click);
    let Ok(Acting::Send { owner, action }) = acting else {
        panic!("{label} takes no click");
    };
    ws.dispatch(&owner, &action);
}

fn send(ws: &mut Workspace, text: &str) {
    ws.send(TALK, TALK, data(&json!({ "msg": "send", "value": text })));
}

#[test]
fn a_new_user_is_welcomed_with_examples_to_open() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = launch(user.path(), &Memory::default());
    publish(&mut ws, json!({}));
    let welcome = drawn(&ws, WELCOME);
    assert!(welcome.contains("You ask. Simple builds the window."));
    assert!(welcome.contains("Run a factory of agents"), "{welcome}");
    assert!(!drawn(&ws, TALK).contains("Plan a weekend trip"));
    // The launcher grew for it.
    assert_eq!(shell_state(&ws, "roomy"), Some(true.into()));

    press(&mut ws, WELCOME, "Run a factory of agents");
    assert_eq!(shell_state(&ws, "example"), Some("factory".into()));
    ws.send(SHELL, SHELL, "new".into());
    press(&mut ws, WELCOME, "More examples");
    assert_eq!(shell_state(&ws, "place"), Some("examples".into()));
    ws.send(SHELL, SHELL, "new".into());

    // The user's own chat ends it, as hiding the examples does.
    let mut hidden = examples();
    hidden["hidden"] = true.into();
    publish(&mut ws, json!({ "examples": hidden }));
    assert!(ws.slot(WELCOME).is_none());
    assert!(drawn(&ws, TALK).contains("Plan a weekend trip"));
    publish(&mut ws, json!({}));
    assert!(ws.slot(WELCOME).is_some());
    let own = json!([{ "id": "c1", "owner": "shell", "cwd": "/mods/window-1", "status": "live" }]);
    publish(&mut ws, json!({ "chats": own }));
    assert!(ws.slot(WELCOME).is_none());
}

/// The titles on the cards, in order.
fn cards(ws: &Workspace) -> Vec<String> {
    let welcome = drawn(ws, WELCOME);
    let all = examples();
    let mut found: Vec<(usize, String)> = all["list"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|example| {
            let title = example["title"].as_str()?;
            Some((welcome.find(&format!("{title:?}"))?, title.to_owned()))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, title)| title).collect()
}

const FACTORY: &str = "Run a factory of agents";

#[test]
fn each_launch_begins_with_other_examples_beside_the_factory() {
    let user = tempfile::tempdir().unwrap();
    let memory = Memory::default();
    let mut seen: Vec<Vec<String>> = Vec::new();
    for _ in 0..2 {
        let mut ws = launch(user.path(), &memory);
        publish(&mut ws, json!({}));
        seen.push(cards(&ws));
        drop(ws);
    }
    for shown in &seen {
        assert_eq!((shown.len(), shown[0].as_str()), (3, FACTORY), "{seen:?}");
    }
    assert!(seen[0][1..].iter().all(|title| !seen[1].contains(title)));
}

#[test]
fn the_cards_turn_one_at_a_time_for_as_long_as_they_show() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = launch(user.path(), &Memory::default());
    let window = |active: bool| WindowState {
        active,
        size: Some((760, 500)),
        ..WindowState::default()
    };
    ws.set_window(window(true));
    publish(&mut ws, json!({}));
    let waits = |ws: &mut Workspace| {
        ws.take_outbox()
            .iter()
            .any(|(to, _, msg)| to == "clock" && msg.get("start").is_some())
    };
    let done = data(&json!({ "clock": "simple-welcome", "done": true }));
    let hover = |phase: &str| data(&json!({ "msg": "cards", "phase": phase }));
    assert!(waits(&mut ws));
    let first = cards(&ws);

    // Not on each second it counts, under the pointer or behind another window.
    ws.send(
        "provider:clock",
        WELCOME,
        data(&json!({ "clock": "simple-welcome", "left": 3 })),
    );
    ws.send(WELCOME, WELCOME, hover("hover"));
    ws.send("provider:clock", WELCOME, done.clone());
    assert_eq!(cards(&ws), first);
    ws.send(WELCOME, WELCOME, hover("leave"));
    assert!(waits(&mut ws));
    ws.set_window(window(false));
    ws.send("provider:clock", WELCOME, done.clone());
    assert_eq!(cards(&ws), first);
    ws.set_window(window(true));
    assert!(waits(&mut ws));

    let mut seen: std::collections::BTreeSet<String> = first.iter().cloned().collect();
    let mut back = 0;
    for _ in 0..60 {
        let before = cards(&ws);
        ws.send("provider:clock", WELCOME, done.clone());
        let now = cards(&ws);
        let changed = now.iter().filter(|title| !before.contains(title)).count();
        assert_eq!((now.len(), now[0].as_str(), changed), (3, FACTORY, 1));
        back += usize::from(now == first);
        seen.extend(now);
        assert!(waits(&mut ws), "it rests");
    }
    assert!(seen.len() > 5, "{seen:?}");
    assert!(back > 1, "it never comes round");

    // Its timer goes with it.
    ws.send(SHELL, SHELL, data(&json!({ "example": "factory" })));
    assert!(ws.slot(WELCOME).is_none());
    assert!(
        ws.take_outbox()
            .iter()
            .any(|(to, _, msg)| to == "clock" && msg.get("stop").is_some())
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn installing_an_agent_waits_until_something_is_sent() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = launch(user.path(), &Memory::default());
    publish(&mut ws, json!({ "agents": [] }));
    assert!(ws.slot(WELCOME).is_some() && ws.slot(SETUP).is_none());

    ws.take_outbox();
    send(&mut ws, "Plan my week");
    assert!(
        ws.take_outbox()
            .iter()
            .all(|(_, _, msg)| msg.get("start").is_none())
    );
    assert!(ws.slot(WELCOME).is_none());
    assert!(drawn(&ws, SETUP).contains("Choose an agent to start"));
    let talk = drawn(&ws, TALK);
    assert!(talk.contains("Plan my week") && talk.contains("Your message is kept"));

    // With one there, the words are still in the box, to send.
    publish(&mut ws, json!({}));
    assert!(ws.slot(SETUP).is_none());
    assert!(drawn(&ws, TALK).contains("Plan my week"));
    ws.take_outbox();
    ws.send(TALK, TALK, "send-draft".into());
    assert!(
        ws.take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("start").is_some())
    );
}

#[test]
fn an_agent_can_be_installed_before_anything_is_sent() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = launch(user.path(), &Memory::default());
    publish(&mut ws, json!({ "agents": [] }));
    press(&mut ws, TALK, "Install an agent");
    assert!(ws.slot(WELCOME).is_none());
    assert!(drawn(&ws, SETUP).contains("Choose an agent to start"));
    assert!(!drawn(&ws, TALK).contains("Your message is kept"));

    // Back to the examples, also from a message held back, which stays.
    press(&mut ws, TALK, "Not now");
    assert!(ws.slot(WELCOME).is_some() && ws.slot(SETUP).is_none());
    send(&mut ws, "Plan my week");
    press(&mut ws, TALK, "Not now");
    assert!(ws.slot(WELCOME).is_some() && ws.slot(SETUP).is_none());
    assert!(drawn(&ws, TALK).contains("Plan my week"));

    // With an agent there is nothing to install: it is listed, alone too.
    let controls = json!({ "claude": { "name": "Claude" } });
    publish(&mut ws, json!({ "controls": controls }));
    let talk = drawn(&ws, TALK);
    assert!(talk.contains("\"Claude\"") && !talk.contains("Install an agent"));

    // The next launch begins with the welcome again.
    let user = tempfile::tempdir().unwrap();
    let memory = Memory::default();
    let mut ws = launch(user.path(), &memory);
    publish(&mut ws, json!({ "agents": [] }));
    press(&mut ws, TALK, "Install an agent");
    drop(ws);
    let mut ws = launch(user.path(), &memory);
    publish(&mut ws, json!({ "agents": [] }));
    assert!(ws.slot(WELCOME).is_some() && ws.slot(SETUP).is_none());
}

#[test]
fn room_is_asked_for_once_a_launch() {
    let user = tempfile::tempdir().unwrap();
    let memory = Memory::default();
    let grows = |ws: &mut Workspace| {
        let asked = ws.take_requests();
        asked
            .iter()
            .any(|(_, request)| matches!(request, Request::Grow(Room::AtLeast { .. })))
    };
    for _ in 0..2 {
        let mut ws = launch(user.path(), &memory);
        publish(&mut ws, json!({}));
        assert!(grows(&mut ws));

        // Back from an example, the window keeps the size the user gave it.
        ws.send(SHELL, SHELL, data(&json!({ "example": "factory" })));
        assert!(ws.slot(WELCOME).is_none());
        grows(&mut ws);
        ws.send(SHELL, SHELL, "new".into());
        assert!(ws.slot(WELCOME).is_some());
        assert!(!grows(&mut ws));
    }
}

#[test]
fn an_install_under_way_shows_over_the_welcome() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = launch(user.path(), &Memory::default());
    let install = json!({ "agent": "claude", "name": "Claude", "step": "Unpacking…" });
    let setup = json!({ "looked": "ready", "looking": false, "installable": ["claude"], "install": install });
    publish(&mut ws, json!({ "agents": [], "setup": setup }));
    assert!(drawn(&ws, SETUP).contains("Installing Claude"));
}

/// Simple with the chat `c1` in window 1, and the windows `numbers` written.
fn with_windows(numbers: &[u32], memory: &Memory) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    for number in numbers {
        write(
            user.path(),
            &format!("mods/window-{number}/main.luau"),
            "return mod { tab = { title = \"Trip\" }, view = function() return ui.text \"A map\" end }",
        );
    }
    let mut ws = launch(user.path(), memory);
    publish(&mut ws, json!({}));
    send(&mut ws, "Plan a trip");
    let started =
        json!({ "reply": "agent-chat-start", "ok": true, "chat": "c1", "cwd": "/mods/window-1" });
    ws.send("provider:chat", TALK, data(&started));
    (user, ws)
}

fn say(ws: &mut Workspace, prompts: &[&str]) {
    let rows: Vec<Value> = prompts
        .iter()
        .map(|key| json!({ "type": "user", "key": key, "text": key }))
        .collect();
    let chat = json!([{
        "id": "c1", "owner": "shell", "cwd": "/mods/window-1", "status": "live",
        "view": { "status": "idle", "accepts": true, "rows": rows },
    }]);
    publish(ws, json!({ "chats": chat }));
}

#[test]
fn the_first_window_says_once_that_it_can_be_changed() {
    let (_user, mut ws) = with_windows(&[1], &Memory::default());
    say(&mut ws, &["p1"]);
    assert!(drawn(&ws, HINT).contains(HINTS), "{}", drawn(&ws, TALK));
    // The next message puts it away.
    say(&mut ws, &["p1", "p2"]);
    assert!(!drawn(&ws, HINT).contains(HINTS));

    let (_user, mut ws) = with_windows(&[1], &Memory::default());
    say(&mut ws, &["p1"]);
    ws.send(HINT, HINT, "close".into());
    say(&mut ws, &["p1"]);
    assert!(!drawn(&ws, HINT).contains(HINTS));

    // No window yet, or not the first.
    for windows in [&[][..], &[1, 2][..]] {
        let (_user, mut ws) = with_windows(windows, &Memory::default());
        say(&mut ws, &["p1"]);
        assert!(ws.slot(HINT).is_none(), "{windows:?}");
    }
}

/// What the window's drawing takes as a card turns, and with each word of an
/// answer beside the user's first window. `MOONFRAME_SIMPLE_REPO=DIR` times
/// another checkout:
/// `cargo test --release -p moonframe-core onboarding_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn onboarding_cost() {
    const ROUNDS: usize = 1000;
    let told = |what: &str, mut took: Vec<std::time::Duration>| {
        let mut took = took.split_off(ROUNDS / 10);
        took.sort();
        let at = |part: usize| took[took.len() * part / 100];
        println!("{what}: p50 {:.1?}, p95 {:.1?}", at(50), at(95));
    };
    let user = tempfile::tempdir().unwrap();
    let mut ws = launch(user.path(), &Memory::default());
    publish(&mut ws, json!({}));
    if ws.slot(WELCOME).is_some() {
        let done = data(&json!({ "clock": "simple-welcome", "done": true }));
        let turned = (0..ROUNDS).map(|_| {
            let done = done.clone();
            let started = std::time::Instant::now();
            ws.send("provider:clock", WELCOME, done);
            let took = started.elapsed();
            ws.take_outbox();
            took
        });
        told("a card turning", turned.collect());
    }

    let (_user, mut ws) = with_windows(&[1], &Memory::default());
    say(&mut ws, &["p1"]);
    let words = "Some words of an answer. ".repeat(20);
    let streamed = (0..ROUNDS).map(|round| {
        let mut rows = vec![json!({ "type": "user", "key": "p1", "text": "Plan a trip" })];
        rows.extend((0..40).map(|row| {
            let text = if row == 39 {
                format!("{words}{round}")
            } else {
                words.clone()
            };
            json!({ "type": "answer", "key": format!("a{row}"), "text": text })
        }));
        let service = data(&json!({
            "available": true, "default": "claude", "agents": ["claude"], "cwd": "/mods",
            "chats": [{
                "id": "c1", "owner": "shell", "cwd": "/mods/window-1", "status": "live",
                "view": { "status": "working", "accepts": true, "rows": rows },
            }],
        }));
        let started = std::time::Instant::now();
        std::hint::black_box(ws.set_host("chat", service));
        let took = started.elapsed();
        ws.take_outbox();
        took
    });
    told("a word beside the first window", streamed.collect());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
