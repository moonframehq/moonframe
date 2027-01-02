//! Exercise the real shell and its guarded workflow modal.
#![cfg(unix)]
use {
    super::{
        plugin_packages::{data, host},
        simple_default_plugins::open_simple,
    },
    crate::{Acting, Data, SHELL, ViewAct, Workspace},
    serde_json::{Value, json},
};

const PAGE: &str = "shell/workflow-library#library";

fn say(ws: &mut Workspace, mut value: Value) {
    if value.get("workflow_reply").is_some() && value.get("ticket").is_none() {
        let slot = ws.slot(PAGE).unwrap().state().unwrap().unwrap();
        value["ticket"] = json!(slot.get("key").unwrap().as_str().unwrap());
    }
    ws.send(PAGE, PAGE, data(value));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn click(ws: &mut Workspace, label: &str) {
    let tree = ws.view_tree(PAGE, &|_| true, &|_, _| None).unwrap();
    let node = tree
        .nodes
        .iter()
        .find(|n| n.name == label)
        .unwrap_or_else(|| panic!("{label}: {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(PAGE, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("{label} unavailable")
    };
    ws.dispatch(&owner, &action);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn request(ws: &mut Workspace, op: &str) -> Data {
    let out = ws.take_outbox();
    let msg = out
        .iter()
        .filter(|(to, from, _)| to == "chat" && from == PAGE)
        .find_map(|(_, _, r)| r.get("workflow"))
        .unwrap_or_else(|| panic!("Expected {op}, got {out:?}"));
    assert_eq!(msg.get("op"), Some(&Data::from(op)));
    msg.clone()
}

fn open(ws: &mut Workspace) {
    host(
        ws,
        "chat",
        json!({"available":true,"agents":["codex"],"default":"codex","chats":[],
        "saved":[{"id":"saved-1","name":"Planner","created":"456"}],
        "controls":{"codex":{"model":{"id":"model","choices":[{"id":"alpha","name":"Alpha"}]}}}}),
    );
    ws.send(SHELL, SHELL, "workflows".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    request(ws, "list");
    say(
        ws,
        json!({"workflow_reply":"list","data":{"items":[{"id":"one","title":"Digest","agent":"codex","model":"alpha","checks":1}]}}),
    );
}

fn review(ws: &mut Workspace, connections: &[&str]) {
    open(ws);
    say(ws, json!({"open":"one"}));
    request(ws, "open");
    say(
        ws,
        json!({"workflow_reply":"open","data":{"parameters":[{"name":"topic"}],
        "item":{"id":"one","revision":2,"seed":{"id":"saved-1","created":"456"},
        "spec":{"title":"Digest","instructions":"Report {{topic}}","agent":"codex","model":"alpha","connections":connections}}}}),
    );
    say(ws, json!({"param":"topic","value":"apples"}));
    click(ws, "Review run");
    let asked = request(ws, "prepare");
    assert_eq!(
        asked.get("values").unwrap().get("topic"),
        Some(&"apples".into())
    );
    say(
        ws,
        json!({"workflow_reply":"prepare","data":{"prompt":"Workflow — Digest\n\nReport apples"}}),
    );
}

#[test]
fn imports_need_review_and_explicit_save() {
    let (_dir, mut ws) = open_simple(&[]);
    open(&mut ws);
    click(&mut ws, "Import");
    say(&mut ws, json!({"field":"text","value":"{}"}));
    click(&mut ws, "Review import");
    request(&mut ws, "import");
    say(
        &mut ws,
        json!({"workflow_reply":"import","ticket":"previous","error":"stale"}),
    );
    say(
        &mut ws,
        json!({"workflow_reply":"import","data":{"spec":{"title":"Digest","instructions":"Review"}}}),
    );
    assert!(
        !ws.take_outbox()
            .iter()
            .any(|(_, _, m)| m.get("start").is_some() || m.get("workflow").is_some())
    );
    say(
        &mut ws,
        json!({"field":"instructions","value":"Review {{project}}"}),
    );
    let slot = ws.slot(PAGE).unwrap().state().unwrap().unwrap();
    assert!(!format!("{slot:?}").contains("Review {{project}}"));
    click(&mut ws, "Save workflow");
    let save = request(&mut ws, "save");
    assert_eq!(
        save.get("spec").unwrap().get("instructions"),
        Some(&"Review {{project}}".into())
    );
    assert!(save.get("id").is_none());
}

#[test]
fn run_uses_a_new_chat_with_the_selected_model_and_saved_ui() {
    let (_dir, mut ws) = open_simple(&[]);
    review(&mut ws, &[]);
    click(&mut ws, "Run in new chat");
    let out = ws.take_outbox();
    let (_, from, start) = out
        .iter()
        .find(|(_, _, msg)| msg.get("start").is_some())
        .unwrap_or_else(|| panic!("{out:?}"));
    assert_ne!(from, "shell/agent-chat#talk-1");
    assert_eq!(start.get("start"), Some(&"codex".into()));
    assert_eq!(
        start.get("settings").unwrap().get("model"),
        Some(&"alpha".into())
    );
    assert_eq!(start.get("seed"), Some(&"saved-1".into()));
    assert_eq!(start.get("seed_created"), Some(&"456".into()));
}

#[test]
fn scheduling_opens_a_private_unsaved_form() {
    let (_dir, mut ws) = open_simple(&["schedules"]);
    review(&mut ws, &[]);
    click(&mut ws, "Schedule…");
    request(&mut ws, "schedule");
    let page = "schedules#shown";
    ws.send(
        "provider:chat",
        page,
        data(json!({"workflow_draft":{"title":"Digest","text":"Report apples"}})),
    );
    ws.send(
        "provider:chat",
        page,
        data(json!({"schedules":{"enabled":true,"zone":"UTC","days":[]}})),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let state = ws.slot(page).unwrap().state().unwrap().unwrap();
    assert_eq!(
        state.get("draft").unwrap().get("text"),
        Some(&"Report apples".into())
    );
    assert!(
        !ws.take_outbox()
            .iter()
            .any(|(_, _, m)| m.get("scheduler") == Some(&"save".into()))
    );
}

#[test]
fn a_required_connection_must_be_ready_and_is_picked_for_the_new_chat() {
    let (_dir, mut ws) = open_simple(&["schedules"]);
    review(&mut ws, &["mcp:planner"]);
    let tree = ws.view_tree(PAGE, &|_| true, &|_, _| None).unwrap();
    for action in ["Run in new chat", "Schedule…"] {
        assert!(
            tree.nodes.iter().any(|n| n.name == action && n.disabled),
            "{}",
            tree.lines()
        );
    }
    host(
        &mut ws,
        "mcp",
        json!({"servers":[{"name":"planner","enabled":true,"state":"ready","new_chats":false}]}),
    );
    click(&mut ws, "Run in new chat");
    assert!(
        ws.take_outbox()
            .iter()
            .any(|(_, _, m)| m.get("start").is_some()
                && m.get("servers").and_then(|s| s.get("planner")) == Some(&Data::from(true)))
    );
}

#[test]
fn saving_from_share_opens_a_private_draft_for_the_shown_chat() {
    let (_dir, mut ws) = open_simple(&[]);
    host(
        &mut ws,
        "chat",
        json!({"available":true, "default":"codex", "agents":["codex"],
        "cwd":"/mods", "chats":[{"id":"a","owner":"shell","cwd":"/mods/window-1","status":"live"}]}),
    );
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    let share = "shell/chat-share#share-1";
    ws.send(share, share, "open".into());
    ws.send(share, share, "workflow".into());
    assert_eq!(request(&mut ws, "draft").get("chat"), Some(&"a".into()));
    say(
        &mut ws,
        json!({"workflow_reply":"draft","data":{"spec":{"title":"Plan","instructions":"Private details"}}}),
    );
    let tree = ws.agent_tree(SHELL, &|_| true, &|_, _| None).unwrap();
    assert!(!tree.lines().contains("Private details"));
    say(&mut ws, json!("close"));
    ws.send(SHELL, SHELL, "workflows".into());
    request(&mut ws, "list");
}
