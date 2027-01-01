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

#[test]
fn group_discussion_is_separate_from_agent_requests_and_controls_use_the_room_generation() {
    let (_dir, mut ws) = simple(&Entries::default());
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    let Data::Map(mut service) = crate::tests::simple_copies::service(&[]) else {
        panic!()
    };
    service.insert("shared_notes".into(), true.into());
    service.insert("group_chat".into(), true.into());
    service.insert("alternate_relay".into(), true.into());
    service.insert("live_links".into(), map([("a", true.into())]));
    ws.set_host("chat", Data::Map(service));
    ws.send(PANEL, PANEL, "toggle".into());
    let view = |ws: &crate::Workspace| format!("{:?}", ws.slot(PANEL).unwrap().view().unwrap());
    assert!(view(&ws).contains("Start group chat"));
    ws.send("provider:chat", PANEL, map([("suggested", "Anna".into())]));
    ws.take_outbox();
    ws.send(PANEL, PANEL, "relay".into());
    assert!(view(&ws).contains("Amsterdam first"));
    ws.send(PANEL, PANEL, "group".into());
    assert_eq!(sent(&mut ws, "note").get("note"), Some(&"group".into()));
    ws.send("provider:chat", PANEL, map([("opening", "g".into())]));
    let frame = |messages: Vec<Data>| {
        map([
            ("generation", "g".into()),
            (
                "frame",
                map([
                    ("me", Data::Integer(0)),
                    (
                        "people",
                        Data::List(vec![
                            map([
                                ("id", Data::Integer(0)),
                                ("name", "Anna".into()),
                                ("role", "ask".into()),
                            ]),
                            map([
                                ("id", Data::Integer(1)),
                                ("name", "Ben".into()),
                                ("role", "chat".into()),
                            ]),
                        ]),
                    ),
                    ("messages", Data::List(messages)),
                    ("posted", true.into()),
                ]),
            ),
        ])
    };
    ws.send("provider:chat", PANEL, frame(vec![]));
    assert!(view(&ws).contains("No messages yet"), "{:?}", ws.problems());
    assert!(view(&ws).contains("Remove"));
    for (raw, target) in [
        ("Hello @agent", "everyone"),
        ("@agent test", "agent"),
        ("@claude test", "agent"),
        ("@everyone test", "everyone"),
    ] {
        ws.send(
            PANEL,
            PANEL,
            map([("msg", "post".into()), ("value", raw.into())]),
        );
        let msg = sent(&mut ws, "input");
        assert_eq!(msg.get("input").unwrap().get("to"), Some(&target.into()));
        ws.send("provider:chat", PANEL, frame(vec![]));
    }
    ws.send(
        "provider:chat",
        PANEL,
        frame(vec![map([
            ("id", Data::Integer(8)),
            ("author", Data::Integer(1)),
            ("name", "Ben".into()),
            ("text", "Question".into()),
            ("delivery", "pending".into()),
        ])]),
    );
    assert!(view(&ws).contains("Forward to agent"));
    let approve = |g: &str| {
        map([
            ("forward", g.to_owned().into()),
            ("message", Data::Integer(8)),
            ("chat", "a".into()),
        ])
    };
    ws.send(PANEL, PANEL, approve("g"));
    assert!(ws.take_outbox().is_empty(), "confirmation required");
    ws.send(
        PANEL,
        PANEL,
        map([
            ("review", "g".into()),
            ("message", Data::Integer(8)),
            ("chat", "a".into()),
        ]),
    );
    assert!(view(&ws).contains("Send as my prompt"));
    ws.send(PANEL, PANEL, approve("old"));
    assert!(ws.take_outbox().is_empty());
    ws.send(PANEL, PANEL, approve("g"));
    assert_eq!(sent(&mut ws, "note").get("note"), Some(&"forward".into()));

    // Automatic tool approval or Auto disables forwarding in the panel.
    for (field, value) in [
        ("auto_accept", map([("auto_accept", true.into())])),
        ("mode_free", map([("mode", map([("free", true.into())]))])),
    ] {
        let Data::Map(mut service) = crate::tests::simple_copies::service(&[]) else {
            panic!()
        };
        let Data::List(mut chats) = service.remove("chats").unwrap() else {
            panic!()
        };
        let Data::Map(mut chat) = chats.pop().unwrap() else {
            panic!()
        };
        chat.insert("view".into(), value);
        chats.push(Data::Map(chat));
        service.insert("chats".into(), Data::List(chats));
        service.insert("shared_notes".into(), true.into());
        service.insert("group_chat".into(), true.into());
        service.insert("live_links".into(), map([("a", true.into())]));
        ws.set_host("chat", Data::Map(service));
        assert!(
            view(&ws).contains("Turn off Auto and automatic tool approval"),
            "expected blocked notice for {field}"
        );
        ws.send(
            PANEL,
            PANEL,
            map([
                ("review", "g".into()),
                ("message", Data::Integer(8)),
                ("chat", "a".into()),
            ]),
        );
        assert!(!view(&ws).contains("Send as my prompt"), "{field}");
    }
    let Data::Map(mut service) = crate::tests::simple_copies::service(&[]) else {
        panic!()
    };
    service.insert("shared_notes".into(), true.into());
    service.insert("group_chat".into(), true.into());
    service.insert("live_links".into(), map([("a", true.into())]));
    service.insert("auto".into(), map([("a", map([("state", "idle".into())]))]));
    ws.set_host("chat", Data::Map(service));
    assert!(view(&ws).contains("Turn off Auto and automatic tool approval"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
