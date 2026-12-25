//! Simple's chats whose agent runs on another of the user's computers: where
//! one is picked, what its start asks for, and how it is drawn.
use {
    super::*,
    crate::{AppLayer, Roots, SHELL, entries::Entries},
    serde_json::{Value, json},
};

const TALK: &str = "shell/agent-chat#talk-1";

fn data(value: &Value) -> Data {
    match value {
        Value::Null => Data::Nil,
        Value::Bool(value) => (*value).into(),
        Value::Number(number) => Data::Integer(number.as_i64().unwrap()),
        Value::String(text) => text.as_str().into(),
        Value::Array(list) => Data::List(list.iter().map(data).collect()),
        Value::Object(map) => Data::map(map.iter().map(|(key, value)| (key.clone(), data(value)))),
    }
}

fn simple(entries: &Entries) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("examples/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(app),
        None,
        user.path().to_owned(),
    );
    let mut ws = Workspace::open(entries.apply(roots), false);
    ws.take_outbox();
    (user, ws)
}

fn publish(ws: &mut Workspace, chats: Value, hosts: Value) {
    ws.set_host(
        "chat",
        data(&json!({
            "available": true, "default": "claude", "agents": ["claude"], "cwd": "/mods",
            "chats": chats, "hosts": hosts,
        })),
    );
    ws.take_outbox();
}

/// What was sent to the chat provider with `key`.
fn sent(ws: &mut Workspace, key: &str) -> Vec<Data> {
    let sent = ws.take_outbox().into_iter();
    sent.filter(|(to, _, msg)| to == "chat" && msg.get(key).is_some())
        .map(|(_, _, msg)| msg)
        .collect()
}

fn drawn(ws: &Workspace, slot: &str) -> String {
    format!("{:?}", ws.slot(slot).unwrap().view().unwrap())
}

fn prompt(ws: &mut Workspace) -> Data {
    let send = json!({ "msg": "send", "value": "Watch the disks" });
    ws.send(TALK, TALK, data(&send));
    sent(ws, "start").remove(0)
}

fn studio() -> Value {
    let choices = json!([{ "id": "default", "name": "Ask" }, { "id": "auto", "name": "Auto" }]);
    let mode = json!({ "id": "mode", "name": "Mode", "send": "mode", "kind": "select",
        "current": "auto", "current_name": "Auto", "choices": choices });
    json!([{ "id": "studio", "name": "Studio", "state": "ready", "agents": ["codex"],
        "controls": { "codex": { "name": "Codex", "mode": mode, "settings": [] } } }])
}

#[test]
fn a_new_chat_starts_here_unless_another_computer_is_picked() {
    let (_user, mut ws) = simple(&Entries::default());
    publish(&mut ws, json!([]), json!([]));
    assert!(!drawn(&ws, TALK).contains("This computer"));
    publish(&mut ws, json!([]), studio());
    assert!(drawn(&ws, TALK).contains("This computer"));

    // Picked, it is asked for its agents, and none is started ahead there.
    ws.send(TALK, TALK, data(&json!({ "machine": "studio" })));
    let asked = sent(&mut ws, "look_host");
    assert_eq!(asked[0].get("look_host"), Some(&"studio".into()));
    let shown = drawn(&ws, TALK);
    assert!(
        shown.contains("Studio") && shown.contains("Codex"),
        "{shown}"
    );

    // The agent wanted, unless that computer lacks it, and a brief of its own.
    let start = prompt(&mut ws);
    assert_eq!(start.get("host"), Some(&"studio".into()));
    assert_eq!(start.get("start"), Some(&"".into()));
    assert_eq!(start.get("prefers"), Some(&"claude".into()));
    let modes = start.get("modes").unwrap();
    assert_eq!(modes.get("codex"), Some(&"default".into()));
    let Some(Data::String(brief)) = start.get("context") else {
        panic!("no brief")
    };
    assert!(brief.contains("another computer than the app: \"Studio\""));
    assert!(!brief.contains("--check") && !brief.contains("{machine}"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn one_picked_and_then_not_is_a_start_here() {
    let (_user, mut ws) = simple(&Entries::default());
    publish(&mut ws, json!([]), studio());
    ws.send(TALK, TALK, data(&json!({ "machine": "studio" })));
    ws.send(TALK, TALK, data(&json!({ "machine": "" })));
    ws.take_outbox();
    let start = prompt(&mut ws);
    assert_eq!(start.get("host"), None);
    assert_eq!(start.get("start"), Some(&"claude".into()));
}

#[test]
fn a_chat_elsewhere_says_where_and_its_window_runs_confined() {
    let folder = tempfile::tempdir().unwrap();
    write(
        folder.path(),
        "main.luau",
        r#"return mod {
          tab = { title = "Disks", props = { chat = "right" } },
          view = function(_, app) return ui.text(`disks {tostring(app.chat)}`) end,
        }"#,
    );
    let entries = Entries::default();
    let shown = entries.add_received("remote-a", folder.path()).unwrap();
    let (_user, mut ws) = simple(&entries);
    let chat = |away: Value| {
        json!([{ "id": "a", "owner": SHELL, "agent": "claude",
            "cwd": "/home/me/.local/state/moonframe/chats/0f/window-4",
            "status": if away.is_null() { "live" } else { "reconnecting" },
            "host": { "id": "studio", "name": "Studio", "away": away, "mod": shown },
            "view": { "status": "idle", "accepts": true, "title": "Disks",
                "rows": [{ "type": "answer", "key": "e1", "text": "Half full" }] } }])
    };
    publish(&mut ws, chat(Value::Null), studio());
    let open = json!({ "open": { "chat": "a", "window": 4 } });
    ws.send(SHELL, SHELL, data(&open));
    simple_plugins::sized(&mut ws, 1200, 760);
    let window = format!("{shown}#shown");
    assert!(drawn(&ws, &window).contains("disks nil"));

    let talk = |ws: &Workspace| drawn(ws, TALK);
    assert!(talk(&ws).contains("The agent runs on Studio"));
    assert!(!talk(&ws).contains("This computer"));

    // Away, it says so and can be tried now; what was said stays.
    publish(&mut ws, chat(json!("Studio can't be reached.")), studio());
    let status = drawn(&ws, TALK);
    assert!(status.contains("Half full"), "{status}");
    assert!(status.contains("Studio can't be reached."), "{status}");
    ws.send(TALK, TALK, "try-now".into());
    let woken = sent(&mut ws, "wake");
    assert_eq!(woken[0].get("focus"), Some(&"a".into()));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
