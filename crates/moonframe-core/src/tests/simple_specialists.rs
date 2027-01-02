//! Open the actual library from Simple, preview a local role, and check
//! that using it is a draft edit with no message or global agent change.
use super::{simple_plugins::simple, *};

const CHAT: &str = "shell/agent-chat#talk-1";
const LIBRARY: &str = "shell/agent-chat#talk-1/specialist-library#library-1";

fn ask(ws: &mut Workspace, action: &str) -> Data {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let (_, _, request) = ws
        .take_outbox()
        .into_iter()
        .find(|(to, from, _)| to == "agent_skill" && from == LIBRARY)
        .unwrap();
    assert_eq!(request.get("library"), Some(&Data::from(action)));
    request.get("ticket").unwrap().clone()
}

#[test]
fn review_changes_only_the_draft() {
    let (_dir, mut ws) = simple(&[]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("default", "claude".into()),
            ("agents", Data::List(vec!["claude".into(), "codex".into()])),
        ]),
    );
    ws.set_host("agent_skill", Data::map([("available", true.into())]));
    let _ = ws.view_tree("shell", &|_| true, &|_, _| None).unwrap();
    ws.send(
        CHAT,
        CHAT,
        Data::map([("msg", "draft".into()), ("value", "Check this.".into())]),
    );
    ws.send(LIBRARY, LIBRARY, "open".into());
    let ticket = ask(&mut ws, "list");
    let item = Data::map([
        ("source", "Simple".into()),
        ("name", "Reviewer".into()),
        ("key", "review".into()),
        ("description", "For code".into()),
        ("agent", "codex".into()),
        ("model", "".into()),
        ("skill", false.into()),
        ("body", "Look for regressions".into()),
        ("local_file", true.into()),
    ]);
    ws.send(
        "provider:agent_skill",
        LIBRARY,
        Data::map([
            ("ticket", ticket),
            ("items", Data::List(vec![item.clone()])),
        ]),
    );
    assert!(format!("{:?}", ws.slot(LIBRARY).unwrap().view()).contains("Reviewer"));
    ws.send(
        LIBRARY,
        LIBRARY,
        Data::map([("read", "review".into()), ("source", "Simple".into())]),
    );
    let ticket = ask(&mut ws, "read");
    ws.send(
        "provider:agent_skill",
        LIBRARY,
        Data::map([("ticket", ticket), ("item", item)]),
    );
    let view = format!("{:?}", ws.slot(LIBRARY).unwrap().view());
    assert!(
        view.contains("Look for regressions") && view.contains("Apply and add"),
        "{view}"
    );
    ws.send(
        LIBRARY,
        LIBRARY,
        Data::map([
            ("use", true.into()),
            ("preference", Data::map([("agent", "codex".into())])),
        ]),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let state = ws.slot(CHAT).unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("agent"), Some(&Data::from("codex")));
    assert_eq!(state.get("borrowed"), Some(&Data::Bool(true)));
    assert_eq!(
        state.get("draft"),
        Some(&Data::from(
            "Check this.\nAct as Reviewer for this conversation.\n\nLook for regressions\n\n"
        ))
    );
    for (_, _, msg) in ws.take_outbox() {
        for key in ["start", "prompt", "prefer_agent"] {
            assert!(msg.get(key).is_none(), "{msg:?}");
        }
    }
}

#[test]
fn edits_are_private_and_late_replies_do_not_reopen_the_library() {
    let (_dir, mut ws) = simple(&[]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("default", "claude".into()),
            ("agents", Data::List(vec!["claude".into()])),
        ]),
    );
    ws.set_host("agent_skill", Data::map([("available", true.into())]));
    let _ = ws.view_tree("shell", &|_| true, &|_, _| None).unwrap();
    ws.send(LIBRARY, LIBRARY, "open".into());
    let first = ask(&mut ws, "list");
    ws.send(LIBRARY, LIBRARY, "close".into());
    ws.send(LIBRARY, LIBRARY, "open".into());
    let ticket = ask(&mut ws, "list");
    ws.send(
        "provider:agent_skill",
        LIBRARY,
        Data::map([("ticket", first), ("problem", "Old problem".into())]),
    );
    assert!(!format!("{:?}", ws.slot(LIBRARY).unwrap().view()).contains("Old problem"));
    ws.send(
        "provider:agent_skill",
        LIBRARY,
        Data::map([("ticket", ticket), ("items", Data::List(vec![]))]),
    );
    ws.send(LIBRARY, LIBRARY, "create".into());
    for (key, value) in [
        ("name", "Review Report"),
        ("body", "Review the report privately"),
        ("agent", "claude"),
        ("model", "example-model"),
    ] {
        ws.send(
            LIBRARY,
            LIBRARY,
            Data::map([("field", key.into()), ("value", value.into())]),
        );
    }
    let view = format!("{:?}", ws.slot(LIBRARY).unwrap().view());
    assert!(view.contains("review-report"), "{view}");
    let state = ws.slot(LIBRARY).unwrap().state().unwrap().unwrap();
    assert!(!format!("{state:?}").contains("Review the report privately"));
    ws.send(LIBRARY, LIBRARY, "save".into());
    let (_, _, request) = ws
        .take_outbox()
        .into_iter()
        .find(|(to, from, _)| to == "agent_skill" && from == LIBRARY)
        .unwrap();
    for (key, value) in [
        ("library", "save"),
        ("source", "Simple"),
        ("key", "review-report"),
        ("body", "Review the report privately"),
        ("model", "example-model"),
    ] {
        assert_eq!(request.get(key), Some(&Data::from(value)));
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
