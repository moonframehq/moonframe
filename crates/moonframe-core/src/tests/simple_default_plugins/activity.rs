use super::*;

const PILL: &str = "shell/agent-chat#talk-1/subagents-pill#subagents-a";
const PANEL: &str = "shell/side-panel#side/subagents-panel#subagents-a";
const ID: &str = "82262b31-e85f-4616-b27d-953bb342d5fc";

fn publish(ws: &mut Workspace, stopped: bool) {
    let task = json!({"call_id":ID,"label":"Review notes","detail":"Read fixture.txt",
        "status":if stopped {"stopped"}else{"running"},"stoppable":true,"turn":"t1"});
    let job = json!({"call_id":"job","label":"Background · Plan route","detail":"Running · fixture-model",
        "status":"running","stoppable":true,"turn":"t1"});
    let legacy = json!({"call_id":"older","label":"Old helper","status":"running","turn":"t1"});
    let questions = if stopped {
        json!([])
    } else {
        json!([{"id":17,"title":"Read fixture.txt?",
        "options":[{"name":"Allow once","id":"allow","kind":"allow_once"}]}])
    };
    let chat = json!({
        "id":"a","owner":SHELL,"cwd":"/mods/window-1","status":"live","agent":"moltis",
        "view":{"title":"Activities","status":if stopped {"idle"} else {"working"},
            "permissions":questions,"subagents":[task,job,legacy]}
    });
    host(
        ws,
        "chat",
        json!({"available":true,"default":"moltis","chats":[chat]}),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn setup() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = open_simple(&[]);
    publish(&mut ws, false);
    ws.send(SHELL, SHELL, data(json!({"open":{"chat":"a","window":1}})));
    ws.send(PILL, PILL, "toggle".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn draw(ws: &Workspace, slot: &str) -> String {
    format!("{:?}", ws.slot(slot).unwrap().view().unwrap())
}

fn controls(ws: &mut Workspace) -> Vec<Data> {
    let msgs: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == "chat")
        .map(|(_, _, msg)| msg)
        .filter(|msg| {
            ["cancel", "answer", "stop_activity", "prompt"]
                .iter()
                .any(|key| msg.get(key).is_some())
        })
        .collect();
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    msgs
}

#[test]
fn stop_one_while_approval_waits_then_stop_its_sibling_after_the_parent_is_idle() {
    let (_dir, mut ws) = setup();
    let open = draw(&ws, PILL);
    assert!(open.contains("Review notes") && open.contains("Background · Plan route"));
    assert!(open.contains("Stop Review notes"));
    assert!(!open.contains("Stop Old helper"));
    let talk = "shell/agent-chat#talk-1";
    assert!(draw(&ws, talk).contains("Read fixture.txt?"));
    ws.take_outbox();
    ws.send(PILL, PILL, data(json!({"stop":"older"})));
    assert!(controls(&mut ws).is_empty());
    ws.send(PILL, PILL, data(json!({"stop":ID})));
    assert_eq!(controls(&mut ws), [data(
        json!({"stop_activity":ID,"chat":"a"})
    )]);
    assert!(draw(&ws, talk).contains("Read fixture.txt?"));
    publish(&mut ws, true);
    assert!(!draw(&ws, talk).contains("Read fixture.txt?"));
    assert!(!draw(&ws, PILL).contains("Stop Review notes"));
    ws.send(PILL, PILL, data(json!({"stop":ID})));
    assert!(controls(&mut ws).is_empty());
    ws.send(PILL, PILL, data(json!({"stop":"job"})));
    assert_eq!(controls(&mut ws), [data(
        json!({"stop_activity":"job","chat":"a"})
    )]);
}

#[test]
fn a_progress_board_leaves_the_moltis_stop_controls_available() {
    let (_dir, mut ws) = setup();
    let board = json!({"id":"plan", "title":"Trip", "jobs":[
        {"id":"j1", "owner":ID, "at":1, "title":"Check routes", "line":"Searching",
            "steps":[{"state":"now", "text":"Compare routes"}]}
    ]});
    ws.send(
        "provider:boards",
        SHELL,
        data(json!({"progress_snapshot":{"window":"window-1", "now":2, "board":board}})),
    );
    assert!(
        ws.slot("shell/agent-chat#talk-1/progress-board#compact-plan")
            .is_some()
    );
    assert!(draw(&ws, PILL).contains("Stop Background · Plan route"));
    ws.take_outbox();
    ws.send(PILL, PILL, "close".into());
    ws.send(PILL, PILL, data(json!({"stop":"job"})));
    assert!(controls(&mut ws).is_empty());
}

#[test]
fn panel_stop_rechecks_the_selected_child_and_old_helpers_cannot_be_stopped() {
    let (_dir, mut ws) = setup();
    ws.send(PILL, PILL, data(json!({"show":ID})));
    let details = format!("{PANEL}/subagent-details#did-{ID}");
    assert!(draw(&ws, &details).contains("Read fixture.txt"));
    ws.take_outbox();
    ws.send(&details, &details, "stop".into());
    assert_eq!(controls(&mut ws), [data(
        json!({"stop_activity":ID,"chat":"a"})
    )]);
    publish(&mut ws, true);
    ws.send(&details, &details, "stop".into());
    assert!(controls(&mut ws).is_empty());
    ws.send(PANEL, PANEL, data(json!({"pick":"older"})));
    let old = format!("{PANEL}/subagent-details#did-older");
    ws.send(&old, &old, "stop".into());
    assert!(controls(&mut ws).is_empty());
}

#[test]
fn tool_groups_keep_stops_separate_from_failures() {
    let (_dir, mut ws) = open_simple(&[]);
    let talk = "shell/agent-chat#talk-1";
    let mixed = json!({
        "type":"tools", "key":"e1", "count":2, "status":"stopped",
        "title":"Review notes", "failed":1, "stopped":1, "items":[
            {"type":"tool", "id":"read", "kind":"read", "title":"Read file", "status":"failed"},
            {"type":"tool", "id":ID, "kind":"subagent", "title":"Check notes", "status":"stopped"}
        ]
    });
    let old = json!({
        "type":"tools", "key":"e2", "count":1, "status":"failed",
        "title":"Sub-agent cancelled", "failed":1, "items":[]
    });
    let chat = json!({
        "id":"a","owner":SHELL,"cwd":"/mods/window-1","status":"live","agent":"moltis",
        "view":{"title":"Activities","status":"idle","rows":[mixed,old]}
    });
    host(
        &mut ws,
        "chat",
        json!({"available":true,"default":"moltis","chats":[chat]}),
    );
    ws.send(SHELL, SHELL, data(json!({"open":{"chat":"a","window":1}})));
    let closed = draw(&ws, talk);
    assert_eq!(closed.matches("1 stopped").count(), 1);
    assert_eq!(closed.matches("1 failed").count(), 2);
    ws.send(talk, talk, data(json!({"fold":"e1","open":true})));
    let expanded = draw(&ws, talk);
    assert!(expanded.contains("Check notes") && expanded.contains("Read file"));
    assert_eq!(expanded.matches("circle-stop").count(), 2);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
