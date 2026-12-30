//! Drive the actual Agent Desk activity, its virtual list and Simple's shell.
//! The provider boundary is in memory. No processes or real prompts are needed.
use {
    super::{
        plugin_packages::{Opened, data, host, sent, simple, state, tell},
        simple_plugins::sized,
        *,
    },
    crate::{Acting, Grants, Input, ListWindow, ViewAct, ViewTree},
    serde_json::{Value, json},
};

const DESK: &str = "agent-desk#shown";
const PANEL: &str = "shell/app-chat#app-chat";
const TALK: &str = "shell/app-chat#app-chat/agent-chat#talk-app-agent-desk";
const TREE: &str = "/trees/window-3";

fn session(id: &str, folder: &str, turn: &str) -> Value {
    json!({
        "id": id, "agent": "codex", "owner": SHELL, "cwd": folder, "status": "live",
        "view": { "title": format!("Session {id}"), "status": turn }
    })
}

fn service(chats: Value) -> Value {
    json!({
        "available": true, "default": "codex", "agents": ["codex"],
        "cwd": "/profile/mods", "chats": chats,
    })
}

fn allow(ws: &mut Workspace, read_chats: bool) {
    let plugin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/agent-desk");
    ws.set_roots(ws.roots().clone().granting(&plugin, Grants {
        read_chats,
        ..Grants::default()
    }));
}

fn opened(chats: Value, reads: bool) -> Opened {
    let (user, mut ws) = simple("agent-desk");
    allow(&mut ws, reads);
    sized(&mut ws, 1050, 690);
    host(
        &mut ws,
        "projects",
        json!({
            "projects": [{
                "path": "/code/atlas", "branch": "main",
                "worktrees": [
                    {"path": "/code/atlas", "branch": "main"},
                    {"path": TREE, "branch": "fix/login"}
                ]
            }]
        }),
    );
    host(&mut ws, "chat", service(chats));
    ws.take_outbox();
    show(&mut ws);
    (user, ws)
}

fn show(ws: &mut Workspace) {
    tell(ws, SHELL, SHELL, json!({"activity": "agent-desk"}));
    assert_eq!(state(ws, SHELL, "app"), Some("agent-desk".into()));
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(DESK, &|_| true, &|_, _| None).unwrap()
}

fn click(ws: &mut Workspace, label: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| {
            node.local_message
                && (node.name == label || node.name.starts_with(&format!("{label} ")))
        })
        .unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(DESK, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("{label} takes no click")
    };
    assert_eq!(owner, DESK);
    ws.dispatch(&owner, &action);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn search(ws: &mut Workspace, value: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| node.role == "textbox")
        .unwrap();
    let Ok(Acting::Fill {
        owner,
        change: Some(msg),
        text,
        ..
    }) = ws.view_act(
        DESK,
        &|_| true,
        &node.reference,
        &ViewAct::Fill(value.to_owned()),
    )
    else {
        panic!("no search field")
    };
    ws.send(&owner, &owner, Input::message(&msg, &text));
}

fn passive(ws: &mut Workspace) -> Vec<Data> {
    let messages = sent(ws, "chat");
    for msg in &messages {
        for key in ["start", "warm", "prompt", "send", "resume", "permission"] {
            assert!(msg.get(key).is_none(), "{msg:?}");
        }
        assert_ne!(msg.get("wake"), Some(&true.into()), "{msg:?}");
    }
    messages
}

#[test]
fn grouped_by_checkout_and_status_with_search_and_favorites() {
    let mut waiting = session("review", "/trees/window-3/src", "working");
    waiting["waiting"] = json!(true);
    waiting["asks"] = json!("permission");
    waiting["favorite"] = json!(true);
    let mut ended = session("past", "/profile/mods/window-8", "working");
    ended["status"] = json!("ended");
    let mut other = session("other", "/code/atlas", "idle");
    other["owner"] = json!("other-plugin");
    let chats = json!([
        session("build", "/code/atlas", "working"),
        waiting,
        ended,
        other,
        session("internal", "/profile/ideas", "working"),
    ]);
    let (_user, mut ws) = opened(chats, false);
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("fix/login") && lines.contains("Simple windows"),
        "{lines}"
    );
    assert!(
        !lines.contains("Session other") && !lines.contains("internal"),
        "{lines}"
    );
    click(&mut ws, "atlas");
    assert!(!tree(&ws).lines().contains("Session review"));
    search(&mut ws, "FIX/LOGIN");
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Session review") && !lines.contains("Session build"),
        "{lines}"
    );
    click(&mut ws, "Clear search");
    click(&mut ws, "Status");
    let lines = tree(&ws).lines();
    assert!(
        lines.find("Needs you").unwrap() < lines.find("Working").unwrap(),
        "{lines}"
    );
    assert!(
        lines.contains("Permission") && lines.contains("Ended"),
        "{lines}"
    );
    click(&mut ws, "Favorites only");
    assert!(!tree(&ws).lines().contains("Session past"));
    click(&mut ws, "All statuses");
    click(&mut ws, "Working");
    assert!(tree(&ws).lines().contains("No matching sessions"));
    click(&mut ws, "Clear filters");
    assert!(tree(&ws).lines().contains("Session past"));
    passive(&mut ws);
}

#[test]
fn status_changes_move_the_same_session_and_refresh_its_action() {
    let mut chat = session("upload", "/code/uploader", "working");
    chat["view"] = Value::Null;
    chat["status"] = json!("reconnecting");
    let (_user, mut ws) = opened(json!([chat]), false);
    click(&mut ws, "Status");
    assert!(tree(&ws).lines().contains("Reconnecting"));
    chat["status"] = json!("live");
    chat["waiting"] = json!(true);
    host(&mut ws, "chat", service(json!([chat])));
    assert!(tree(&ws).lines().contains("Review"));
    chat["waiting"] = json!(false);
    chat["status"] = json!("failed");
    host(&mut ws, "chat", service(json!([chat])));
    assert!(tree(&ws).lines().contains("Failed"));
    chat["status"] = json!("live");
    chat["unread"] = json!(true);
    chat["view"] = json!({ "title": "Verify upload", "status": "idle" });
    host(&mut ws, "chat", service(json!([chat])));
    assert!(tree(&ws).lines().contains("Unread"));
    chat["unread"] = json!(false);
    host(&mut ws, "chat", service(json!([chat])));
    click(&mut ws, "Details for Verify upload");
    assert!(!tree(&ws).lines().contains("New chat here"));
    click(&mut ws, "Continue");
    let opened = ws.topic("simple/open").unwrap();
    assert_eq!(opened.get("chat"), Some(&"upload".into()));
    assert_eq!(opened.get("title"), Some(&"Verify upload".into()));
    passive(&mut ws);
}

#[test]
fn continue_opens_the_existing_shell_chat_without_waking_it() {
    let (_user, mut ws) = opened(
        json!([session("topic", "/profile/mods/window-17", "idle")]),
        false,
    );
    click(&mut ws, "Continue");
    assert_eq!(state(&ws, SHELL, "app"), None);
    assert_eq!(state(&ws, SHELL, "current"), Some(1.into()));
    assert_eq!(
        ws.topic("simple/open"),
        Some(&data(json!({
            "chat": "topic", "window": 17, "title": "Session topic", "n": 1
        })))
    );
    let requests = passive(&mut ws);
    assert!(
        requests
            .iter()
            .any(|msg| msg.get("focus") == Some(&"topic".into()))
    );
    assert!(
        requests
            .iter()
            .any(|msg| msg.get("open_past") == Some(&"topic".into())
                && msg.get("wake") == Some(&false.into()))
    );
    assert!(ws.slot("shell/agent-chat#talk-1").is_some());
    show(&mut ws);
    click(&mut ws, "Continue");
    assert_eq!(state(&ws, SHELL, "heard"), Some(2.into()));
    assert_eq!(state(&ws, SHELL, "last"), Some(1.into()));
}

fn busy() -> Value {
    let mut chat = session("inspect", TREE, "working");
    chat["transcript"] = json!({"entries": [{"text": "PRIVATE raw history"}]});
    chat["view"]["rows"] = json!([
        {"type": "user", "key": "u", "text": "PRIVATE prompt"},
        {"type": "answer", "key": "a", "text": "PRIVATE response"},
        {"type": "tools", "key": "t", "status": "running", "items": [
            {"type": "thought", "text": "PRIVATE thought"},
            {"type": "tool", "id": "x", "status": "done", "title": "PRIVATE finished"},
            {"type": "tool", "id": "y", "status": "running", "title": "Run tests", "detail": "PRIVATE output"},
            {"type": "tool", "id": "z", "status": "pending", "title": "PRIVATE duplicate"}
        ]}
    ]);
    chat["view"]["activities"] = json!([
        {"call_id": "z", "label": "Check release", "detail": "PRIVATE subagent"}
    ]);
    chat
}

#[test]
fn running_labels_require_consent_and_selection_and_never_reach_the_draft() {
    let (_user, mut ws) = opened(json!([busy()]), false);
    click(&mut ws, "Details for Session inspect");
    let plain = tree(&ws).lines();
    assert!(
        plain.contains("Open the chat to see tool activity"),
        "{plain}"
    );
    assert!(!plain.contains("Run tests") && !plain.contains("Check release"));

    passive(&mut ws);

    // Changing grants reloads the entire shell (including its launcher).
    // Start with permission so only the desk's own actions are measured.
    let (_allowed, mut ws) = opened(json!([busy()]), true);
    assert!(!tree(&ws).lines().contains("Run tests"));
    click(&mut ws, "Details for Session inspect");
    let visible = tree(&ws).lines();
    assert!(
        visible.contains("Run tests") && visible.contains("Check release"),
        "{visible}"
    );
    assert!(!visible.contains("PRIVATE"), "{visible}");
    let stored = format!("{:?}", ws.slot(DESK).unwrap().state());
    assert!(!stored.contains("Run tests") && !stored.contains("PRIVATE"));

    click(&mut ws, "Draft beside");
    let ask = ws.topic("simple/app-chat").unwrap();
    assert_eq!(ask.get("app"), Some(&"agent-desk".into()));
    assert_eq!(ask.get("show"), Some(&"side".into()));
    let text = ask
        .get("context")
        .unwrap()
        .get("text")
        .unwrap()
        .as_str()
        .unwrap();
    assert_eq!(
        text,
        "Session “Session inspect”\natlas / fix/login · codex · Working\n"
    );
    assert!(ws.slot(TALK).is_some());
    passive(&mut ws);

    let mut ended = busy();
    ended["status"] = json!("ended");
    host(&mut ws, "chat", service(json!([ended])));
    assert!(tree(&ws).lines().contains("No running tools reported"));
    host(&mut ws, "chat", service(json!([busy()])));
    assert!(tree(&ws).lines().contains("Run tests"));
    allow(&mut ws, false);
    assert!(!tree(&ws).lines().contains("Run tests"));
    host(&mut ws, "chat", service(json!([])));
    assert!(tree(&ws).lines().contains("No sessions yet"));
    assert!(!tree(&ws).lines().contains("Session inspect"));
}

#[test]
fn the_shell_owns_the_panel_and_only_its_user_send_starts_a_chat() {
    let (_user, mut ws) = opened(json!([]), false);
    let first = state(&ws, PANEL, "key").unwrap();
    click(&mut ws, "Chat beside");
    assert_eq!(
        ws.topic("simple/app-chat").unwrap().get("key"),
        Some(&first)
    );
    assert!(ws.slot(TALK).is_some());
    assert_ne!(state(&ws, PANEL, "key"), Some(first));
    click(&mut ws, "Close chat");
    assert!(ws.slot(TALK).is_none());
    click(&mut ws, "Chat beside");
    assert!(ws.slot(TALK).is_some());
    assert_eq!(state(&ws, PANEL, "refused"), None);
    passive(&mut ws);

    tell(
        &mut ws,
        TALK,
        TALK,
        json!({"msg": "send", "value": "Plan my day"}),
    );
    let requests = sent(&mut ws, "chat");
    assert!(
        requests
            .iter()
            .any(|msg| msg.get("start") == Some(&"codex".into())),
        "{requests:?}"
    );
}

#[test]
fn a_project_chat_opens_without_a_window_or_offers_a_new_draft_in_its_checkout() {
    let (_user, mut ws) = opened(json!([session("fix", TREE, "working")]), false);
    click(&mut ws, "Open");
    assert_eq!(
        ws.topic("simple/open").unwrap().get("window"),
        Some(&0.into())
    );
    show(&mut ws);
    click(&mut ws, "Details for Session fix");
    click(&mut ws, "New chat here");
    assert_eq!(
        state(&ws, SHELL, "folder"),
        Some(data(json!({ "path": TREE })))
    );
    assert_eq!(state(&ws, SHELL, "current"), None);
    passive(&mut ws);
}

#[test]
fn a_remote_window_and_earlier_chats_are_reachable() {
    let mut remote = session(
        "elsewhere",
        "/home/me/moonframe/chats/k/window-14",
        "working",
    );
    remote["waiting"] = json!(true);
    remote["asks"] = json!("question");
    let (_user, mut ws) = opened(json!([remote]), false);
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Remote windows") && lines.contains("Question"),
        "{lines}"
    );
    click(&mut ws, "Review");
    assert_eq!(
        ws.topic("simple/open").unwrap().get("window"),
        Some(&14.into())
    );
    show(&mut ws);
    click(&mut ws, "Earlier Chats");
    assert_eq!(state(&ws, SHELL, "history"), Some(true.into()));
    passive(&mut ws);
}

/// Measure the same shell publishing 100 chats with the desk closed and
/// open, then a search edit. Time the host update, excluding fixture creation.
#[test]
#[ignore = "timing samples, run in release with --ignored --nocapture"]
fn streaming_and_filtering_cost() {
    use std::time::{Duration, Instant};
    fn report(what: &str, mut samples: Vec<Duration>) {
        samples.sort();
        eprintln!(
            "{what} p50 {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
    }
    let mut chats = vec![busy()];
    for n in 1..100 {
        chats.push(session(&format!("c{n}"), "/code/atlas", "idle"));
    }
    let (_user, mut ws) = opened(json!(chats), true);
    click(&mut ws, "Earlier Chats");
    for visible in [false, true] {
        if visible {
            show(&mut ws);
            ws.set_list_window(DESK, "desk-sessions", ListWindow { start: 0, len: 16 });
            click(&mut ws, "Details for Session inspect");
        }
        let mut publish = Vec::new();
        let mut filter = Vec::new();
        let mut redraw = Vec::new();
        for round in 0..120 {
            chats[0]["view"]["rows"][1]["text"] = json!(format!("Writing {round}"));
            let snapshot = data(service(json!(chats)));
            let start = Instant::now();
            ws.set_host("chat", snapshot);
            if round >= 20 {
                publish.push(start.elapsed());
            }
            if visible {
                let msg = data(
                    json!({"msg": "query", "value": if round % 2 == 0 { "session" } else { "" }}),
                );
                let start = Instant::now();
                ws.send(DESK, DESK, msg);
                if round >= 20 {
                    filter.push(start.elapsed());
                }
                // Also isolate the desk from the shell, with a full read of
                // the visible rows instead of the normal checked-row reuse.
                let start = Instant::now();
                let view = ws.fresh_view(DESK).unwrap().unwrap();
                if round >= 20 {
                    redraw.push(start.elapsed());
                }
                drop(view);
            }
        }
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        report(
            if visible {
                "Desk visible"
            } else {
                "Desk closed"
            },
            publish,
        );
        if visible {
            report("Search", filter);
            report("Desk view alone, full read", redraw);
        }
    }
}
