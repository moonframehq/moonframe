//! Simple's chats whose agent runs on another of the user's computers: where
//! one is picked, what its start asks for, and how it is drawn.
use {
    crate::{AppLayer, Roots, SHELL, entries::Entries, tests::*},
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
        path: root.join("apps/simple"),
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
    assert_eq!(start.get("worker"), None);
    assert_eq!(start.get("start"), Some(&"".into()));
    assert_eq!(start.get("prefers"), Some(&"claude".into()));
    let modes = start.get("modes").unwrap();
    assert_eq!(modes.get("codex"), Some(&"default".into()));
    let Some(Data::String(brief)) = start.get("context") else {
        panic!("no brief")
    };
    assert!(brief.contains("another computer than the app: \"{machine}\""));
    assert!(!brief.contains("--check"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn worker_is_picked_only_for_the_selected_remote_chat() {
    let (_user, mut ws) = simple(&Entries::default());
    publish(&mut ws, json!([]), studio());
    assert!(!drawn(&ws, TALK).contains("Worker ID"));
    ws.send(TALK, TALK, data(&json!({ "machine": "studio" })));
    assert!(drawn(&ws, TALK).contains("Worker ID"));
    ws.send(
        TALK,
        TALK,
        data(&json!({ "msg":"worker-id", "value":"Build_2" })),
    );
    let start = prompt(&mut ws);
    assert_eq!(start.get("host"), Some(&"studio".into()));
    assert_eq!(start.get("worker"), Some(&"Build_2".into()));
    ws.send(
        "chat",
        TALK,
        data(&json!({"reply":"agent-chat-start","ok":false,"error":"Invalid worker"})),
    );
    assert!(drawn(&ws, TALK).contains("Watch the disks"));
    ws.send(TALK, TALK, data(&json!({ "machine": "" })));
    ws.send(TALK, TALK, data(&json!({ "machine": "studio" })));
    assert_eq!(prompt(&mut ws).get("worker"), None);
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
            "host": { "id": "studio", "name": "Studio", "away": away, "mod": shown, "worker":"Build_2" },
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
    assert!(
        status.contains("worker_exec runs on worker Build_2"),
        "{status}"
    );
    assert!(!status.contains("Worker ID"));
    assert!(status.contains("Half full"), "{status}");
    assert!(status.contains("Studio can't be reached."), "{status}");
    ws.send(TALK, TALK, "try-now".into());
    let woken = sent(&mut ws, "wake");
    assert_eq!(woken[0].get("focus"), Some(&"a".into()));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// The brief's own examples, and each ready-made component as it says to call
/// it: an agent there can't check its window, so what it is told has to work.
#[test]
fn what_the_brief_teaches_works_in_a_confined_window() {
    let brief = include_str!("../../../../apps/simple/components/simple-remote.luau");
    let mut windows: Vec<String> = brief
        .split("```lua\n")
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap().to_owned())
        .collect();
    assert_eq!(windows.len(), 2);
    let calls = [
        r#"use "route-map" { grow = true, travel = "bike", stops = { { label = "1", lat = 37.7749, lon = -122.4194 }, { label = "2", lat = 36.2704, lon = -121.8081 } } }"#,
        r##"use "diagram-board" { id = "d", pages = { { id = "p", title = "P", shapes = { { id = "a", kind = "box", x = 0, y = 0, w = 130, h = 56, label = "A", fill = "#c7d2fe" }, { id = "b", kind = "sticky", x = 200, y = 0, w = 130, h = 56, label = "B" } }, links = { { id = "l", from = "a", to = "b", label = "x", dashed = true } } } } }"##,
        r#"use "line-chart" { labels = { "Mon", "Tue" }, series = { { name = "Errors", points = { 3, 6 } } }, max = 10, ticks = { "10", "5", "0" }, width = 600, height = 180 }"#,
        r#"use "bar-chart" { series = { { name = "Passed", tone = "success" }, { name = "Failed", tone = "danger" } }, buckets = { { label = "Mon", values = { 42, 1 } } }, axis = true, slot = 60, height = 160 }"#,
        r#"use "metric" { label = "Lowest week", value = "$26.4M", note = "n" }"#,
        r#"use "table" { grow = true, columns = { { key = "name", title = "Name" }, { key = "size", title = "Size", width = 90, align = "right", mono = true } }, rows = { { id = "a", name = "a.log", size = "2 MB" } } }"#,
        r#"use "timeline" { entries = { { id = "a", day = "Mon", time = "9:00", title = "T", detail = "d", tone = "accent" } } }"#,
        r#"use "key-values" { rows = { { "Branch", "main" } }, width = 80 }"#,
        r#"use "kanban-column" { title = "Doing", use "board-card" { title = "Login bug", badge = "High" } }"#,
        r##"use "markdown" { text = "# Notes" }"##,
        r#"ui.row { gap = "small", align = "center", ui.button { "Label", msg = "x", icon = "check", variant = "outline" }, ui.icon "map", ui.input { id = "i", value = "", change = "typed" }, ui.spacer(), ui.divider() }"#,
        r#"ui.column { max_width = 640, style = { padding = { 8, 12 }, background = "card", radius = 10 }, ui.text { "words", size = "small", weight = "semibold", tone = "muted", wrap = true } }"#,
    ];
    // Every component it names is among those tried.
    for named in brief.split("- `use \"").skip(1) {
        let call = format!("use \"{}\"", named.split('"').next().unwrap());
        assert!(calls.iter().any(|tried| tried.contains(&call)), "{call}");
    }
    windows
        .extend(calls.map(|call| format!("return mod {{ view = function() return {call} end }}")));
    let folder = tempfile::tempdir().unwrap();
    let entries = Entries::default();
    let names: Vec<String> = windows
        .iter()
        .enumerate()
        .map(|(n, window)| {
            let at = folder.path().join(n.to_string());
            write(&at, "main.luau", window);
            entries.add_received(&format!("w{n}"), &at).unwrap()
        })
        .collect();
    let (_user, mut ws) = simple(&entries);
    for (name, window) in names.iter().zip(&windows) {
        let chat = json!([{ "id": name, "owner": SHELL, "agent": "claude", "status": "live",
            "cwd": "/home/me/.local/state/moonframe/chats/0f/window-4",
            "host": { "id": "studio", "name": "Studio", "mod": name } }]);
        publish(&mut ws, chat, json!([]));
        let open = json!({ "open": { "chat": name, "window": 4 } });
        ws.send(SHELL, SHELL, data(&open));
        simple_plugins::sized(&mut ws, 1200, 760);
        let slot = ws.slot(&format!("{name}#shown")).expect(window);
        assert_eq!(slot.error(), None, "{window}");
        assert!(slot.view().is_some(), "{window}");
        assert!(ws.problems().is_empty(), "{window}: {:?}", ws.problems());
    }
}

#[test]
fn an_agent_elsewhere_gets_this_computers_tools_only_from_the_user() {
    let (_user, mut ws) = simple(&Entries::default());
    let chat = |tools: Value, status: &str| {
        json!([{ "id": "a", "owner": SHELL, "agent": "claude", "status": "live",
            "cwd": "/home/me/.local/state/moonframe/chats/0f/window-4",
            "host": { "id": "studio", "name": "Studio", "tools": tools },
            "view": { "status": status, "accepts": true, "title": "Disks", "rows": [] } }])
    };
    let off = json!({ "on": false, "busy": false, "folders": [], "allowed": [], "asks": [] });
    publish(&mut ws, chat(off, "idle"), studio());
    let open = json!({ "open": { "chat": "a", "window": 4 } });
    ws.send(SHELL, SHELL, data(&open));
    simple_plugins::sized(&mut ws, 1200, 760);
    ws.take_outbox();

    // Its computer's name opens them; the switch is off, and offers no folder.
    let tools = format!("{TALK}/chat-machine/chat-tools#tools-a");
    let tools = ws
        .slot(&tools)
        .map(|_| tools.clone())
        .unwrap_or_else(|| format!("{TALK}/chat-tools#tools-a"));
    ws.send(&tools, &tools, "toggle".into());
    let shown = drawn(&ws, &tools);
    assert!(shown.contains("Let it use this computer"), "{shown}");
    assert!(!shown.contains("Share a folder"), "{shown}");
    ws.send(&tools, &tools, data(&json!({ "ask": { "on": true } })));
    let asked = sent(&mut ws, "tools").remove(0);
    assert_eq!(asked.get("tools"), Some(&"a".into()));
    assert_eq!(asked.get("on"), Some(&true.into()));
    ws.send(
        &tools,
        &tools,
        data(&json!({ "reply": "chat-tools", "ok": false, "error": "Not now." })),
    );
    assert!(drawn(&ws, &tools).contains("Not now."));

    // On, a folder the user picks is shared, and a call shows its real path.
    let on = json!({ "on": true, "busy": false, "allowed": ["look"],
        "folders": [{ "name": "Taxes", "path": "/Users/me/Taxes" }],
        "asks": [{ "id": 7, "tool": "read_file", "path": "/Users/me/Taxes/a.txt" }] });
    publish(&mut ws, chat(on, "working"), studio());
    let shown = drawn(&ws, &tools);
    assert!(
        shown.contains("Taxes") && shown.contains("without asking"),
        "{shown}"
    );
    // The question came after the popover: that is out of its way, and a click
    // has it back, with what may be revoked, while the question waits.
    let open = |ws: &Workspace| match ws.slot(&tools).unwrap().view().unwrap() {
        Node::Popover(popover) => popover.open,
        other => panic!("{other:?}"),
    };
    assert!(!open(&ws));
    ws.send(&tools, &tools, "toggle".into());
    assert!(open(&ws));
    ws.send(&tools, &tools, "toggle".into());
    assert!(!open(&ws));
    ws.send(
        &tools,
        &tools,
        data(&json!({ "shared": true, "paths": ["/Users/me/Photos"] })),
    );
    let shared = sent(&mut ws, "tools").remove(0);
    assert_eq!(shared.get("add_folder"), Some(&"/Users/me/Photos".into()));
    ws.send(
        &tools,
        &tools,
        data(&json!({ "shared": true, "cancelled": true })),
    );
    assert!(sent(&mut ws, "tools").is_empty());
    let talk = drawn(&ws, TALK);
    for part in [
        "The agent on Studio wants to read a file",
        "/Users/me/Taxes/a.txt",
        "Don't allow",
    ] {
        assert!(talk.contains(part), "{part}: {talk}");
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn implicit_lumen_keeps_the_displayed_host_model_and_recovers_a_failed_start_or_send() {
    for agents in [json!(["moltis", "pi"]), json!(["moltis"])] {
        let (_user, initial) = simple(&Entries::default());
        let roots = initial.roots().clone();
        drop(initial);
        let store = Memory::default();
        let open = || Workspace::open_with(roots.clone(), false, Some(Box::new(store.clone())));
        let mut ws = open();
        let hosts = |model: &str| {
            json!([{
                "id":"studio", "name":"Studio", "state":"ready", "agents":agents,
                "controls":{"moltis":{"name":"Lumen", "model":{
                    "id":"model","kind":"select","send":"setting","current":model,
                    "current_name":model,"choices":[{"id":"a","name":"A"},{"id":"b","name":"B"}]
                }}}
            }])
        };
        publish(&mut ws, json!([]), hosts("a"));
        ws.send(TALK, TALK, data(&json!({"machine":"studio"})));
        assert!(drawn(&ws, TALK).contains("Lumen"));
        ws.send(
            TALK,
            TALK,
            data(&json!({"msg":"draft","value":"Private draft"})),
        );
        ws.send(
            TALK,
            TALK,
            data(&json!({"drop":true,"paths":["/tmp/note.txt"]})),
        );
        publish(&mut ws, json!([]), hosts("b"));
        for ok in [false, true] {
            ws.send(TALK, TALK, "send-draft".into());
            let start = sent(&mut ws, "start").remove(0);
            assert_eq!(start.get("start"), Some(&"moltis".into()));
            assert_eq!(
                start.get("settings").unwrap().get("model"),
                Some(&"a".into())
            );
            assert!(start.get("draft_hosts").is_none());
            ws.send(
                "provider:chat",
                TALK,
                data(&json!({"reply":"agent-chat-start","ok":ok,"chat":"c1"})),
            );
            if !ok {
                assert!(drawn(&ws, TALK).contains("Private draft"));
            }
        }
        let prompt = sent(&mut ws, "prompt").remove(0);
        assert_eq!(prompt.get("files"), Some(&data(&json!(["/tmp/note.txt"]))));
        let Some(Data::String(ticket)) = prompt.get("id") else {
            panic!()
        };
        assert!(ticket.starts_with("prompt-"));
        ws.flush();
        drop(ws);
        let mut ws = open();
        assert!(sent(&mut ws, "prompt").is_empty());
        publish(
            &mut ws,
            json!([{
                "id":"c1","owner":"shell","cwd":"/mods/window-1","agent":"moltis",
                "host":{"id":"studio","name":"Studio"},"status":"live","view":{"status":"idle","rows":[]}
            }]),
            hosts("b"),
        );
        assert!(drawn(&ws, TALK).contains("Delivery unconfirmed"));
        ws.send(
            "provider:chat",
            TALK,
            data(&json!({"reply":ticket.to_string(),"ok":false,"error":"disconnected"})),
        );
        assert!(drawn(&ws, TALK).contains("Restore draft"));
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
}
