//! Exercise the real message action, shell start and window restore.
use super::*;

const SEAT: &str = "shell/agent-chat#talk-1";

fn source(ws: &mut Workspace) {
    show(ws);
    ws.send(
        SHELL,
        SHELL,
        map([("reply", "open-past:a".into()), ("ok", true.into())]),
    );
    let row = map([
        ("key", "e9".into()),
        ("type", "user".into()),
        ("text", "Change the list".into()),
    ]);
    let q = map([
        ("id", "q1".into()),
        ("edit_token", "token".into()),
        ("text", "later".into()),
    ]);
    let view = map([
        ("status", "idle".into()),
        ("title", "List".into()),
        ("accepts", true.into()),
        ("rows", Data::List(vec![row])),
        ("queue", Data::List(vec![q])),
    ]);
    let chat = map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("agent", "claude".into()),
        ("cwd", "/mods/window-1".into()),
        ("status", "live".into()),
        ("view", view),
    ]);
    ws.set_host(
        "chat",
        map([
            ("available", true.into()),
            ("default", "claude".into()),
            ("cwd", "/mods".into()),
            ("chats", Data::List(vec![chat])),
            (
                "versions",
                map([("window-1", map([("current", "v2".into())]))]),
            ),
        ]),
    );
    settle(ws);
}

fn button(node: &Node, key: &str) -> Option<Action> {
    match node {
        Node::Stack(stack) => stack.children.iter().find_map(|n| button(n, key)),
        Node::Button(b) if !b.disabled => b
            .action
            .clone()
            .filter(|a| matches!(a,Action::Send{msg,..} if msg.get(key).is_some())),
        _ => None,
    }
}

fn confirm(ws: &mut Workspace) -> Vec<Data> {
    let action =
        button(ws.slot(SEAT).unwrap().view().unwrap(), "branch_start").expect("confirmation");
    ws.dispatch(SEAT, &action);
    settle(ws)
}

fn choose_message(ws: &mut Workspace) {
    ws.set_list_window(SEAT, "transcript", crate::ListWindow { start: 0, len: 20 });
    let rows = &ws.list(SEAT, "transcript").unwrap().rows;
    let fork = rows.iter().find_map(|n| button(n, "branch")).expect("fork");
    ws.dispatch(SEAT, &fork);
    let sent = settle(ws);
    assert!(!sent.iter().any(|m| m.get("start").is_some()));
    assert!(text(ws, SEAT).contains("Open fork"));
}

#[test]
fn branch_opens_a_new_seat_restores_its_window_and_leaves_a_borrowed_draft() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    source(&mut ws);
    choose_message(&mut ws);
    let sent = confirm(&mut ws);
    let start = find(&sent, "start");
    assert_eq!(start.get("branch_from"), Some(&"a".into()));
    assert_eq!(start.get("before"), Some(&"e9".into()));
    assert_eq!(start.get("cwd"), Some(&"user:mods/window-*".into()));
    assert!(start.get("load").is_none());
    assert!(format!("{:?}", start.get("context")).contains("independent copy"));
    let reply = map([
        ("action", "start".into()),
        ("reply", start.get("id").unwrap().clone()),
        ("ok", true.into()),
        ("chat", "b".into()),
        ("cwd", "/mods/window-2".into()),
        ("draft", "!do not run".into()),
        ("state", ticked(7)),
    ]);
    ws.send(SHELL, SHELL, reply);
    let sent = settle(&mut ws);
    assert!(!sent.iter().any(|m| m.get("prompt").is_some()));
    let shell = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    let Some(Data::Integer(n)) = shell.get("current") else {
        panic!("no seat")
    };
    assert_ne!(*n, 1);
    let seat = format!("shell/agent-chat#talk-{n}");
    let editor = ws.slot(&seat).unwrap().state().unwrap().unwrap();
    assert_eq!(editor.get("draft"), Some(&"!do not run".into()));
    assert_eq!(editor.get("borrowed"), Some(&true.into()));
    assert!(text(&ws, "window-2#shown").contains("ticked 7"));
    show(&mut ws);
    settle(&mut ws);
    assert!(text(&ws, "window-1#shown").contains("ticked 0"));
}

#[test]
fn a_missing_checkpoint_needs_explicit_consent_for_a_text_only_fork() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    source(&mut ws);
    choose_message(&mut ws);
    let sent = confirm(&mut ws);
    let start = find(&sent, "start");
    assert!(start.get("text_only").is_none());
    let failure = map([
        ("action", "start".into()),
        ("ok", false.into()),
        ("reply", start.get("id").unwrap().clone()),
        (
            "error",
            "The window snapshot for this message is unavailable.".into(),
        ),
    ]);
    ws.send(SHELL, SHELL, failure);
    let sent = settle(&mut ws);
    assert!(!sent.iter().any(|m| m.get("start").is_some()));
    assert!(text(&ws, SEAT).contains("Fork text only"));
    let sent = confirm(&mut ws);
    let retry = find(&sent, "start");
    assert_eq!(retry.get("text_only"), Some(&true.into()));
    assert_ne!(retry.get("id"), start.get("id"));
    assert_eq!(retry.get("before"), start.get("before"));
}

#[test]
fn duplicate_and_prompt_both_capture_the_live_state_and_the_queue_edits_in_place() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    source(&mut ws);
    ws.send("window-1#shown", "window-1#shown", "tick".into());
    ws.send(SEAT, SEAT, map([("suggest", "Next".into())]));
    let sent = settle(&mut ws);
    let prompt = find(&sent, "prompt");
    assert_eq!(prompt.get("checkpoint"), Some(&true.into()));
    let captured = find(&sent, "prompt_state");
    assert_eq!(captured.get("prompt_state"), prompt.get("snapshot_id"));
    assert_eq!(ticks(captured), Some(Data::Integer(1)));
    let editor = format!("{SEAT}/chat-edit-queued#edit-q1");
    ws.send(&editor, &editor, "edit".into());
    ws.send(
        &editor,
        &editor,
        map([("msg", "change".into()), ("value", "later today".into())]),
    );
    ws.send(&editor, &editor, "save".into());
    let sent = settle(&mut ws);
    let edit = find(&sent, "edit_queued");
    assert_eq!(edit.get("replacement"), Some(&"later today".into()));
    assert_eq!(edit.get("token"), Some(&"token".into()));
    assert!(edit.get("prompt").is_none());
    ws.send(BOOKMARK, BOOKMARK, "toggle".into());
    settle(&mut ws);
    assert!(text(&ws, BOOKMARK).contains("Duplicate Chat"));
    ws.send(BOOKMARK, BOOKMARK, "duplicate".into());
    settle(&mut ws);
    let sent = confirm(&mut ws);
    let start = find(&sent, "start");
    assert!(start.get("before").is_none());
    assert_eq!(ticks(start), Some(Data::Integer(1)));
}
