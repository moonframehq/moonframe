//! Real Simple shell, including the nested agent-chat component.
use crate::{
    Data, SHELL, Workspace,
    tests::{messaging, simple_plugins::simple},
};

fn publish(ws: &mut Workspace, parent: &str, pending: bool) {
    let row = Data::map([
        ("id", "helper:a:0".into()),
        ("name", "Scout".into()),
        ("task", "Review the list".into()),
        ("controls", Data::List(vec!["click Item".into()])),
        ("log", Data::List(vec![])),
        (
            "status",
            if pending {
                "Ready"
            } else {
                "Working"
            }
            .into(),
        ),
    ]);
    let batch = Data::map([
        ("chat", parent.into()),
        ("id", "batch".into()),
        ("pending", pending.into()),
        ("rows", Data::List(vec![row])),
    ]);
    let chat = Data::map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-1".into()),
        ("status", "live".into()),
        (
            "view",
            Data::map([
                ("status", "idle".into()),
                ("title", "Work".into()),
                ("rows", Data::List(vec![])),
            ]),
        ),
    ]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("default", "claude".into()),
            ("cwd", "/mods".into()),
            ("chats", Data::List(vec![chat])),
            ("helpers", Data::List(vec![batch])),
        ]),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn click(ws: &mut Workspace, card: &str, label: &str) -> Data {
    let view = ws.slot(card).unwrap().view().unwrap();
    let action = messaging::buttons(view)
        .into_iter()
        .find(|b| b.label == label)
        .unwrap()
        .action
        .clone()
        .unwrap();
    ws.take_outbox();
    ws.dispatch(card, &action);
    let (_, from, msg) = ws
        .take_outbox()
        .into_iter()
        .find(|(to, _, msg)| to == "chat" && msg.get("helper").is_some())
        .unwrap();
    assert_eq!(from, card);
    msg.get("helper").unwrap().clone()
}

#[test]
fn helpers_are_reviewed_and_controlled_in_the_originating_chat() {
    let (_dir, mut ws) = simple(&[]);
    publish(&mut ws, "other", true);
    let open = Data::map([("chat", "a".into()), ("window", Data::Integer(1))]);
    ws.send(SHELL, SHELL, Data::map([("open", open)]));
    let lines = |ws: &Workspace| {
        ws.view_tree(SHELL, &|_| true, &|_, _| None)
            .unwrap()
            .lines()
    };
    assert!(!lines(&ws).contains("Scout"));
    publish(&mut ws, "a", true);
    let card = "shell/agent-chat#talk-1/helper-team#helpers-batch";
    let text = lines(&ws);
    assert!(
        text.contains("Claude Haiku") && text.contains("Review the list"),
        "{text}"
    );
    ws.send(card, card, "remember".into());
    let start = click(&mut ws, card, "Start helpers");
    assert_eq!(start.get("remember"), Some(&Data::Bool(true)));
    assert_eq!(start.get("batch"), Some(&"batch".into()));
    publish(&mut ws, "a", false);
    ws.send(card, card, Data::map([("select", "helper:a:0".into())]));
    assert!(lines(&ws).contains("click Item"));
    ws.send(
        card,
        card,
        Data::map([("msg", "draft".into()), ("value", "Focus on names".into())]),
    );
    let steer = click(&mut ws, card, "Send");
    assert_eq!(steer.get("text"), Some(&"Focus on names".into()));
    let stop = click(&mut ws, card, "Stop");
    assert_eq!(stop.get("id"), Some(&"helper:a:0".into()));
}
