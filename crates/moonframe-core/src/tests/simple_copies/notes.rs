//! The real Simple shell and its guarded note panel.
use crate::{
    Data, SHELL,
    entries::Entries,
    tests::simple_copies::{map, sent, simple},
};

const PANEL: &str = "shell/shared-note#live";

fn enable_notes(ws: &mut crate::Workspace) {
    let Data::Map(mut service) = crate::tests::simple_copies::service(&[]) else {
        panic!("expected a service")
    };
    service.insert("shared_notes".into(), true.into());
    ws.set_host("chat", Data::Map(service));
}

#[test]
fn older_chat_providers_do_not_offer_an_unusable_note() {
    let (_dir, mut ws) = simple(&Entries::default());
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    assert!(ws.slot(PANEL).is_none());
    enable_notes(&mut ws);
    assert!(ws.slot(PANEL).is_some());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn optimistic_typing_stays_visible_and_conflicts_keep_the_draft() {
    let (_dir, mut ws) = simple(&Entries::default());
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    enable_notes(&mut ws);
    ws.send(PANEL, PANEL, "toggle".into());
    assert_eq!(sent(&mut ws, "note").get("note"), Some(&"name".into()));
    ws.send("provider:chat", PANEL, map([("suggested", "Anna".into())]));
    ws.send(PANEL, PANEL, "start".into());
    assert_eq!(sent(&mut ws, "note").get("name"), Some(&"Anna".into()));
    ws.send("provider:chat", PANEL, map([("opening", "one".into())]));
    let frame = |text: &str, reply: Data| {
        map([
            ("generation", "one".into()),
            (
                "frame",
                map([
                    ("me", Data::Integer(0)),
                    ("text", text.to_owned().into()),
                    ("reply", reply),
                    ("revision", Data::Integer(2)),
                    (
                        "people",
                        Data::List(vec![
                            map([("id", Data::Integer(0)), ("name", "Anna".into())]),
                            map([
                                ("id", Data::Integer(1)),
                                ("name", "Ben".into()),
                                ("caret", Data::Integer(1)),
                            ]),
                        ]),
                    ),
                ]),
            ),
        ])
    };
    ws.send("provider:chat", PANEL, frame("abc", Data::Nil));
    let typing = |text: &str| map([("msg", "type".into()), ("value", text.to_owned().into())]);
    ws.send(PANEL, PANEL, typing("abc!"));
    assert_eq!(
        sent(&mut ws, "input").get("input").unwrap().get("base"),
        Some(&"abc".into())
    );
    ws.send(PANEL, PANEL, typing("abc!!"));
    assert!(ws.take_outbox().is_empty());
    ws.send("provider:chat", PANEL, frame("Zabc", Data::Nil));
    let view = |ws: &crate::Workspace| format!("{:?}", ws.slot(PANEL).unwrap().view().unwrap());
    assert!(view(&ws).contains("abc!!"));
    assert!(view(&ws).contains("Ben"));
    assert!(view(&ws).contains("Z┃abc"));
    ws.send("provider:chat", PANEL, frame("Zabc!", "applied".into()));
    let second = sent(&mut ws, "input");
    assert_eq!(
        second.get("input").unwrap().get("base"),
        Some(&"abc!".into())
    );
    assert_eq!(
        second.get("input").unwrap().get("text"),
        Some(&"abc!!".into())
    );
    ws.send("provider:chat", PANEL, frame("changed", "conflict".into()));
    assert!(view(&ws).contains("abc!!"));
    assert!(view(&ws).contains("Use live text"));
    ws.send(PANEL, PANEL, "accept".into());
    assert!(!view(&ws).contains("abc!!"));
    ws.send(
        PANEL,
        PANEL,
        map([("msg", "point".into()), ("caret", Data::Integer(2))]),
    );
    assert_eq!(
        sent(&mut ws, "input").get("input").unwrap().get("caret"),
        Some(&Data::Integer(2))
    );
    assert!(view(&ws).contains("remote_carets: [1]"));
    ws.send(PANEL, PANEL, typing(&"x".repeat(8193)));
    assert!(ws.take_outbox().is_empty());
    ws.send("provider:chat", PANEL, frame("updated", Data::Nil));
    assert!(view(&ws).contains("Too long"));
    ws.send(PANEL, PANEL, typing("changed!"));
    let shortened = sent(&mut ws, "input");
    assert_eq!(
        shortened.get("input").unwrap().get("base"),
        Some(&"changed".into())
    );
    ws.send(
        PANEL,
        PANEL,
        map([("msg", "point".into()), ("caret", Data::Integer(3))]),
    );
    assert!(ws.take_outbox().is_empty());
    ws.send("provider:chat", PANEL, frame("changed!", "applied".into()));
    let movement = sent(&mut ws, "input");
    let point = movement.get("input").unwrap();
    assert_eq!(point.get("caret"), Some(&Data::Integer(3)));
    assert_eq!(point.get("kind"), Some(&"point".into()));
    ws.send(PANEL, PANEL, map([("stop", "old".into())]));
    assert!(ws.take_outbox().is_empty());
    ws.send(PANEL, PANEL, map([("stop", "one".into())]));
    assert_eq!(sent(&mut ws, "note").get("note"), Some(&"stop".into()));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.send("window-1", PANEL, "start".into());
    assert!(ws.take_outbox().is_empty());
    assert!(format!("{:?}", ws.problems()).contains("guarded"));
}
