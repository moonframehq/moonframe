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
        ("remaining", Data::List(vec!["click Item".into()])),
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
    publish_rows(ws, parent, pending, vec![row]);
}

fn publish_rows(ws: &mut Workspace, parent: &str, pending: bool, rows: Vec<Data>) {
    let batch = Data::map([
        ("chat", parent.into()),
        ("id", "batch".into()),
        ("pending", pending.into()),
        ("rows", Data::List(rows)),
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

fn lines(ws: &Workspace) -> String {
    ws.view_tree(SHELL, &|_| true, &|_, _| None)
        .unwrap()
        .lines()
}

#[test]
fn helpers_are_reviewed_and_controlled_in_the_originating_chat() {
    let (_dir, mut ws) = simple(&[]);
    publish(&mut ws, "other", true);
    let open = Data::map([("chat", "a".into()), ("window", Data::Integer(1))]);
    ws.send(SHELL, SHELL, Data::map([("open", open)]));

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

fn report(name: &str, status: &str, detail: &str, remaining: &[&str]) -> Data {
    let list = |items: &[&str]| Data::List(items.iter().map(|item| Data::from(*item)).collect());
    Data::map([
        ("id", name.into()),
        ("name", name.into()),
        ("task", "Check both items".into()),
        (
            "controls",
            if name == "Reader" {
                list(&[])
            } else {
                list(&["click First [e1]", "click Last [e2]"])
            },
        ),
        ("remaining", list(remaining)),
        ("status", status.into()),
        ("detail", detail.into()),
        ("log", list(&[detail])),
    ])
}

fn show_reports(ws: &mut Workspace) {
    publish(ws, "a", false);
    let open = Data::map([("chat", "a".into()), ("window", Data::Integer(1))]);
    ws.send(SHELL, SHELL, Data::map([("open", open)]));
}

#[test]
#[ignore = "timing"]
fn three_helper_report_updates() {
    let (_dir, mut ws) = simple(&[]);
    show_reports(&mut ws);
    let mut times = Vec::new();
    for i in 0..200 {
        let rows = vec![
            report("Scout", "Working", &format!("Update {i}"), &[
                "click First [e1]",
            ]),
            report("Writer", "Working", "Checking the result", &[]),
            report("Reader", "Done", "All clear", &[]),
        ];
        let start = std::time::Instant::now();
        publish_rows(&mut ws, "a", false, rows);
        times.push(start.elapsed().as_micros());
    }
    assert!(lines(&ws).contains("Update 199"));
    times.sort_unstable();
    eprintln!(
        "Three helpers, median {} µs, p95 {} µs",
        times[100], times[189]
    );
}

#[test]
fn reports_track_actions_separately_from_the_final_result() {
    let (_dir, mut ws) = simple(&[]);
    show_reports(&mut ws);
    let card = "shell/agent-chat#talk-1/helper-team#helpers-batch";
    publish_rows(&mut ws, "a", false, vec![
        report("Scout", "Working", "click Last [e2]", &["click First [e1]"]),
        report("Writer", "Working", "Checking the result", &[]),
        report("Reader", "Done", "All clear", &[]),
    ]);
    let text = lines(&ws);
    for part in [
        "Clicked “Last”",
        "1 of 3 done",
        "1 of 2",
        "2 of 2",
        "Checking the result",
        "Read only",
    ] {
        assert!(text.contains(part), "{text}");
    }
    assert!(!text.contains("0 of 0") && !text.contains("[e2]"), "{text}");
    ws.send(card, card, "fold".into());
    let folded = lines(&ws);
    assert!(folded.contains("1 of 3 done") && !folded.contains("Scout"));
    publish_rows(&mut ws, "a", false, vec![
        report(
            "Scout",
            "Review",
            "1 of 2 controls used. Left the first item alone.\n\nWaiting for confirmation.",
            &["click First [e1]"],
        ),
        report("Writer", "Failed", "Offline", &[]),
        report("Reader", "Stopped", "Reading the window", &[]),
    ]);
    assert!(lines(&ws).contains("3 to review"));
    ws.send(card, card, "fold".into());
    let compact = lines(&ws);
    assert!(compact.contains("Left the first item alone."), "{compact}");
    assert!(
        !compact.contains("controls used") && !compact.contains("Waiting for confirmation."),
        "{compact}"
    );
    ws.send(card, card, Data::map([("select", "Scout".into())]));
    let text = lines(&ws);
    for part in [
        "Review",
        "Waiting for confirmation.",
        "Failed",
        "Offline",
        "Stopped before reporting",
    ] {
        assert!(text.contains(part), "{text}");
    }
    let (_, after_first) = text.split_once("Click “First”").unwrap();
    let (first, last) = after_first.split_once("Clicked “Last”").unwrap();
    assert!(
        first.contains("Unused") && !last.contains("Unused"),
        "{text}"
    );
    assert!(
        !text.contains("Stop\n") && !text.contains("Send\n"),
        "{text}"
    );
}
