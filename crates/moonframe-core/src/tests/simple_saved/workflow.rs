use super::*;

#[test]
fn only_reviewed_instructions_join_a_saved_window() {
    const SHARE: &str = "shell/apps-page#apps/saved-uis#saved/share-ui#saved-1";
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    ws.send(SHELL, SHELL, "show-saved".into());
    settle(&mut ws);
    let card = map([
        ("id", "saved-1".into()),
        ("name", "Trip".into()),
        ("updated", "123".into()),
    ]);
    ws.send(
        SAVED,
        SAVED,
        map([
            ("action", "list_ui".into()),
            ("list", Data::List(vec![card])),
        ]),
    );
    ws.send(SAVED, SAVED, map([("menu", "saved-1".into())]));
    ws.send(SAVED, SAVED, map([("act", "share".into())]));
    ws.send(
        SHARE,
        SHARE,
        map([("msg", "purpose".into()), ("value", "Choose a trip".into())]),
    );
    ws.send(SHARE, SHARE, "attach".into());
    let sent = settle(&mut ws);
    assert_eq!(
        find(&sent, "workflow").get("workflow").unwrap().get("op"),
        Some(&"list".into())
    );
    let row = map([
        ("id", "a".into()),
        ("title", "Trip planner".into()),
        ("revision", Data::Integer(3)),
    ]);
    ws.send(
        "provider:chat",
        SHARE,
        map([
            ("workflow_reply", "list".into()),
            ("data", map([("items", Data::List(vec![row]))])),
        ]),
    );
    ws.send(
        SHARE,
        SHARE,
        map([
            ("preview_workflow", "a".into()),
            ("title", "Trip planner".into()),
            ("revision", Data::Integer(3)),
        ]),
    );
    let sent = settle(&mut ws);
    assert_eq!(
        find(&sent, "workflow")
            .get("workflow")
            .unwrap()
            .get("revision"),
        Some(&Data::Integer(3))
    );
    let spec = r#"{"version":1,"title":"Trip planner","instructions":"List nearby trains"}"#;
    ws.send(
        "provider:chat",
        SHARE,
        map([
            ("workflow_reply", "share".into()),
            ("data", map([("text", spec.into())])),
        ]),
    );
    assert!(text(&ws, SHARE).contains("List nearby trains"));
    let persisted = ws.slot(SHARE).unwrap().state().unwrap().unwrap();
    assert!(!format!("{persisted:?}").contains("List nearby trains"));
    ws.send(SHARE, SHARE, "share".into());
    assert!(settle(&mut ws).is_empty());
    ws.send(SHARE, SHARE, "include".into());
    ws.send(SHARE, SHARE, "share".into());
    let sent = settle(&mut ws);
    assert_eq!(
        find(&sent, "send_ui").get("purpose"),
        Some(&"Choose a trip".into())
    );
    assert_eq!(find(&sent, "send_ui").get("attachment"), Some(&spec.into()));
}
