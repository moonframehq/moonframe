//! A permission-free activity in the full Simple shell. All the chats and
//! saved UIs are fixtures. Only the shell may turn a click into a handoff.
use {
    super::{
        plugin_packages::{Opened, data, host, sent, state, tell},
        simple_plugins::sized,
        *,
    },
    crate::{Acting, AppLayer, Grants, Input, ListWindow, Roots, ViewAct, ViewTree, WindowState},
    serde_json::{Value, json},
};

const MANAGER: &str = "window-manager#shown";

fn chat(id: &str, title: &str, cwd: &str) -> Value {
    json!({
        "id": id, "owner": SHELL, "cwd": cwd, "agent": "codex", "status": "live",
        "view": {"title": title, "status": "idle", "rows": [{"type": "answer", "text": "PRIVATE answer"}]},
        "transcript": {"entries": [{"text": "PRIVATE history"}]},
    })
}

fn service() -> Value {
    let mut other = chat("elsewhere", "PRIVATE other owner", "/profile/mods/window-4");
    other["owner"] = json!("other-plugin");
    json!({
        "available": true, "cwd": "/profile/mods", "default": "codex", "agents": ["codex"],
        "chats": [
            chat("plan", "Launch plan", "/profile/mods/window-7"),
            chat("remote", "Deployment", "/home/me/moonframe/chats/box/window-22"),
            chat("git", "PRIVATE checkout", "/trees/window-7"),
            chat("ideas", "PRIVATE job", "/profile/ideas"),
            other,
        ],
        "saved": [
            {"id": "saved-2", "name": "Calendar", "from": "PRIVATE origin", "state": {"text": "PRIVATE state"}},
            {"id": "saved-3", "name": "Missing mod"}
        ],
        "bar": {"kept": ["window-7"]},
    })
}

fn show(ws: &mut Workspace) {
    tell(ws, SHELL, SHELL, json!({"activity": "window-manager"}));
    assert_eq!(state(ws, SHELL, "app"), Some("window-manager".into()));
}

fn opened() -> Opened {
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let package = root.join("examples/plugins/window-manager");
    let user = dir.path().join("user");
    for (id, title, props) in [
        ("window-7", "Roadmap", "props = { app = true }"),
        ("saved-2", "Old tab title", ""),
        ("saved-junk", "PRIVATE scratch", ""),
        ("window-5", "PRIVATE orphan", ""),
    ] {
        write(
            &user,
            &format!("mods/{id}/main.luau"),
            &format!(
                "return mod {{ tab = {{ title = '{title}', {props} }}, view = function() return ui.text 'Fixture' end }}"
            ),
        );
    }
    write(
        &user,
        "mods/whiteboard/main.luau",
        "return mod { region = 'activity', tab = { title = 'Whiteboard' }, view = function() return ui.text 'Board' end }",
    );
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects"), package.clone()],
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        user,
    )
    .granting(&package, Grants::default());
    let mut ws = Workspace::open_with(roots, false, Some(Box::<Memory>::default()));
    sized(&mut ws, 1000, 720);
    host(&mut ws, "chat", service());
    ws.take_outbox();
    show(&mut ws);
    (dir, ws)
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(MANAGER, &|_| true, &|_, _| None).unwrap()
}

fn act(ws: &mut Workspace, label: &str, action: ViewAct) -> Option<Command> {
    let view = tree(ws);
    let node = view
        .nodes
        .iter()
        .find(|n| {
            if label.is_empty() {
                return n.role == "textbox";
            }
            n.name == label || n.name.starts_with(&format!("{label} "))
        })
        .unwrap_or_else(|| panic!("no {label} in {}", view.lines()));
    let result = ws
        .view_act(MANAGER, &|_| true, &node.reference, &action)
        .unwrap();
    let command = match result {
        Acting::Send { owner, action } => {
            assert_eq!(owner, MANAGER);
            ws.dispatch_press(&owner, &action)
        },
        Acting::Fill {
            owner,
            change: Some(msg),
            text,
            ..
        }
        | Acting::FieldKey {
            owner,
            msg: Some(msg),
            value: text,
            ..
        } => {
            assert_eq!(owner, MANAGER);
            ws.send(&owner, &owner, Input::message(&msg, &text));
            None
        },
        other => panic!("unexpected action {other:?}"),
    };
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    command
}

fn click(ws: &mut Workspace, label: &str) {
    assert_eq!(act(ws, label, ViewAct::Click), None);
}

fn passive(ws: &mut Workspace) -> Vec<Data> {
    let requests = sent(ws, "chat");
    for msg in &requests {
        for key in ["start", "prompt", "warm", "resume", "send", "permission"] {
            assert!(msg.get(key).is_none(), "{msg:?}");
        }
        assert_ne!(msg.get("wake"), Some(&true.into()), "{msg:?}");
    }
    requests
}

#[test]
fn saved_window_and_both_kinds_of_app_use_the_shell_and_have_a_way_back() {
    let (_dir, mut ws) = opened();
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Open Calendar") && lines.contains("Open Roadmap"),
        "{lines}"
    );
    assert!(
        !lines.contains("Missing mod") && !lines.contains("PRIVATE"),
        "{lines}"
    );
    for (label, field, destination) in [
        ("Open Calendar", "opened", "saved-2"),
        ("Open Roadmap", "app", "window-7"),
        ("Open Whiteboard", "app", "whiteboard"),
    ] {
        click(&mut ws, label);
        assert_eq!(state(&ws, SHELL, field), Some(destination.into()));
        let from = state(&ws, SHELL, "from").unwrap();
        assert_eq!(from.get("app"), Some(&"window-manager".into()));
        assert_eq!(from.get("asked"), Some(&true.into()));
        if field == "opened" {
            assert!(ws.slot("saved-2#shown").is_some());
            let composer = ws.slot("shell/agent-chat#talk-1").unwrap();
            assert!(!format!("{:?}", composer.view()).contains("chat-warm"));
        }
        passive(&mut ws);
        tell(&mut ws, SHELL, SHELL, json!({"go": {"back": true}}));
        assert_eq!(state(&ws, SHELL, "app"), Some("window-manager".into()));
    }
}

#[test]
fn related_chat_and_remote_window_are_opened_without_waking_an_agent() {
    let (_dir, mut ws) = opened();
    click(&mut ws, "Go to chat · Launch plan");
    assert_eq!(
        ws.topic("simple/open"),
        Some(&data(json!({"n": 1, "chat": "plan", "window": 7})))
    );
    assert!(
        passive(&mut ws)
            .iter()
            .any(|msg| msg.get("open_past") == Some(&"plan".into())
                && msg.get("wake") == Some(&false.into()))
    );
    show(&mut ws);
    click(&mut ws, "Open Deployment");
    assert_eq!(
        ws.topic("simple/open"),
        Some(&data(json!({"n": 2, "chat": "remote", "window": 22})))
    );
    assert_eq!(state(&ws, SHELL, "app"), None);
    show(&mut ws);
    click(&mut ws, "Earlier Chats");
    assert_eq!(state(&ws, SHELL, "history"), Some(true.into()));
    passive(&mut ws);
}

#[test]
fn search_pinning_grouping_and_keyboard_follow_real_targets() {
    let (_dir, mut ws) = opened();
    click(&mut ws, "Group Roadmap");
    tell(
        &mut ws,
        MANAGER,
        MANAGER,
        json!({"msg":"name","value":"Planning"}),
    );
    click(&mut ws, "Apply");
    click(&mut ws, "Pin Calendar");
    click(&mut ws, "Pinned only");
    assert!(!tree(&ws).lines().contains("Open Roadmap"));
    click(&mut ws, "Pinned only");
    click(&mut ws, "Planning");
    assert!(!tree(&ws).lines().contains("Open Roadmap"));
    act(&mut ws, "", ViewAct::Fill("PLANNING launch".into()));
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Open Roadmap") && !lines.contains("Open Calendar"),
        "{lines}"
    );
    click(&mut ws, "Clear search");
    click(&mut ws, "Planning");
    click(&mut ws, "Apps");
    act(&mut ws, "", ViewAct::Press("down".into()));
    act(&mut ws, "", ViewAct::Press("enter".into()));
    assert_eq!(state(&ws, SHELL, "app"), Some("whiteboard".into()));
    tell(&mut ws, SHELL, SHELL, json!({"go":{"back":true}}));
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Planning") && lines.contains("Unpin Calendar"),
        "{lines}"
    );
    passive(&mut ws);
}

#[test]
fn private_changes_do_not_redraw_or_leak_into_state_or_search() {
    let (_dir, mut ws) = opened();
    let revision = |ws: &Workspace| ws.slot(MANAGER).unwrap().content_revision().unwrap();
    let before = revision(&ws);
    let mut fresh = service();
    fresh["chats"][0]["view"]["rows"][0]["text"] = json!("PRIVATE streaming");
    host(&mut ws, "chat", fresh.clone());
    assert_eq!(revision(&ws), before);
    act(&mut ws, "", ViewAct::Fill("PRIVATE".into()));
    assert!(tree(&ws).lines().contains("No matches"));
    let stored = format!("{:?}", ws.slot(MANAGER).unwrap().state());
    for text in ["PRIVATE", "Launch plan", "Deployment", "/profile"] {
        assert!(!stored.contains(text), "{stored}");
    }
    click(&mut ws, "Clear filters");
    fresh["chats"] = json!([]);
    host(&mut ws, "chat", fresh);
    assert!(!tree(&ws).lines().contains("Launch plan"));
    passive(&mut ws);
}

#[test]
fn the_directory_only_shares_titles_and_ids_with_the_open_manager() {
    let (_dir, mut ws) = opened();
    let props = |ws: &Workspace, target: &str| {
        let owner = "shell/app-chat#app-chat";
        let mut found = None;
        ws.slot(owner)
            .unwrap()
            .view()
            .unwrap()
            .instances(&mut |instance| {
                if instance.key(owner) == target {
                    found = Some(instance.props.clone());
                }
            });
        found.unwrap()
    };
    let shown = props(&ws, MANAGER);
    assert_eq!(
        shown.get("saved_uis"),
        Some(&data(json!([{"id":"saved-2", "name":"Calendar"}])))
    );
    let Some(Data::List(apps)) = shown.get("apps") else {
        panic!("missing activity titles")
    };
    for app in apps {
        assert!(
            matches!(app, Data::Map(fields) if fields.keys().all(|key| matches!(key.as_str(), "id" | "title")))
        );
    }
    let mut changed = service();
    changed["saved"][0]["name"] = json!("Events");
    host(&mut ws, "chat", changed);
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Open Events") && !lines.contains("Open Calendar"),
        "{lines}"
    );
    click(&mut ws, "Open Whiteboard");
    let other = props(&ws, "whiteboard#shown");
    assert!(other.get("saved_uis").is_none() && other.get("apps").is_none());
}

#[test]
fn a_hidden_app_or_removed_save_cannot_be_opened_by_an_old_row() {
    let (_dir, mut ws) = opened();
    let mut changed = service();
    changed["bar"]["hidden"] = json!(["whiteboard"]);
    changed["saved"] = json!([]);
    host(&mut ws, "chat", changed);
    let lines = tree(&ws).lines();
    assert!(
        !lines.contains("Open Whiteboard") && !lines.contains("Open Calendar"),
        "{lines}"
    );
    // Simulate clicks already in flight when the shell's records changed.
    for old in [json!({"app": "whiteboard"}), json!({"saved": "saved-2"})] {
        tell(&mut ws, MANAGER, MANAGER, json!({"open": old}));
        assert_eq!(state(&ws, SHELL, "app"), Some("window-manager".into()));
        assert_eq!(state(&ws, SHELL, "opened"), None);
    }
    assert!(tree(&ws).lines().contains("unavailable"));
    passive(&mut ws);
}

#[test]
fn native_window_controls_follow_host_state() {
    let (_dir, mut ws) = opened();
    for (label, cmd) in [
        ("New Simple window", Command::NewWindow),
        ("Minimize", Command::Minimize),
        ("Maximize", Command::Maximize),
        ("Full screen", Command::ToggleFullscreen),
    ] {
        assert_eq!(act(&mut ws, label, ViewAct::Click), Some(cmd));
    }
    ws.set_window(WindowState {
        maximized: true,
        size: Some((1280, 720)),
        ..WindowState::default()
    });
    assert!(tree(&ws).lines().contains("1280 × 720"));
    assert_eq!(
        act(&mut ws, "Restore", ViewAct::Click),
        Some(Command::Maximize)
    );
    ws.set_window(WindowState {
        fullscreen: true,
        ..WindowState::default()
    });
    assert_eq!(
        act(&mut ws, "Exit full screen", ViewAct::Click),
        Some(Command::ToggleFullscreen)
    );
    passive(&mut ws);
}

/// Keep fixture generation out of the timings. The visible list covers
/// about one screen even when there are hundreds of matching windows.
#[test]
#[ignore = "timing samples, run in release with --ignored --nocapture"]
fn window_search_cost() {
    use std::time::Instant;
    let (_dir, mut ws) = opened();
    let mut snapshot = service();
    snapshot["chats"] = Value::Array(
        (1..=200)
            .map(|n| {
                chat(
                    &format!("chat{n}"),
                    &format!("Plan {n}"),
                    &format!("/profile/mods/window-{n}"),
                )
            })
            .collect(),
    );
    host(&mut ws, "chat", snapshot);
    ws.set_list_window(MANAGER, "wm-list", ListWindow { start: 0, len: 16 });
    let mut samples = Vec::new();
    for n in 0..110 {
        let query = if n % 2 == 0 {
            "plan 1"
        } else {
            "plan"
        };
        let message = data(json!({"msg":"query","value":query}));
        let start = Instant::now();
        ws.send(MANAGER, MANAGER, message);
        if n >= 10 {
            samples.push(start.elapsed());
        }
    }
    assert!(tree(&ws).lines().contains("Open Plan"));
    samples.sort();
    eprintln!(
        "Window Manager, 200 chats, search p50 {:?}, p95 {:?}",
        samples[samples.len() / 2],
        samples[samples.len() * 95 / 100]
    );
}
