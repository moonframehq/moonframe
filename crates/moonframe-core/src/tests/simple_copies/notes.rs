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
fn failed_group_join_explains_how_to_retry_and_ignores_the_previous_attempt() {
    let (_dir, mut ws) = simple(&Entries::default());
    enable_notes(&mut ws);
    ws.send(PANEL, PANEL, "toggle".into());
    ws.send("provider:chat", PANEL, map([("suggested", "Cara".into())]));
    ws.take_outbox();
    let view = |ws: &crate::Workspace| format!("{:?}", ws.slot(PANEL).unwrap().view().unwrap());
    let event = |generation: &str, field| {
        map([
            ("generation", generation.to_owned().into()),
            (field, true.into()),
        ])
    };
    for (generation, expected) in [
        ("first", "Paste the complete invite"),
        ("retry", "Relay at capacity. Retry this invite later."),
        ("last", "Could not join"),
    ] {
        ws.send(
            PANEL,
            PANEL,
            map([("msg", "join".into()), ("value", "truncated".into())]),
        );
        assert_eq!(sent(&mut ws, "note").get("note"), Some(&"join".into()));
        ws.send(
            "provider:chat",
            PANEL,
            map([("opening", generation.to_owned().into())]),
        );
        // Late messages from the first attempt must not end a newer one.
        ws.send("provider:chat", PANEL, event("first", "invalid_invite"));
        ws.send("provider:chat", PANEL, event("first", "ended"));
        if generation != "first" {
            assert!(view(&ws).contains("Connecting securely"));
            assert!(!view(&ws).contains("Paste the complete invite"));
            if generation == "retry" {
                ws.send("provider:chat", PANEL, event(generation, "full"));
            }
            ws.send("provider:chat", PANEL, event(generation, "ended"));
        }
        assert!(view(&ws).contains(expected));
        assert!(!view(&ws).contains("truncated"));
    }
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

    // A second invite must still be reachable after a conversation fills a short window.
    ws.set_window(crate::WindowState {
        size: Some((808, 516)),
        ..Default::default()
    });
    let messages = (1..=4)
        .map(|id| {
            map([
                ("id", Data::Integer(id)),
                ("author", Data::Integer(1)),
                ("name", "Ben".into()),
                ("text", "Earlier message".into()),
                ("delivery", "discussion".into()),
            ])
        })
        .collect();
    ws.send("provider:chat", PANEL, frame(messages));
    let Some(crate::Node::Popover(popover)) = ws.slot(PANEL).unwrap().view() else {
        panic!("expected room popover")
    };
    let crate::Node::Stack(panel) = popover.content.as_ref() else {
        panic!("expected room stack")
    };
    assert_eq!(panel.frame.scroll, crate::Scroll::Along);
    assert!(
        panel
            .frame
            .max_height
            .is_some_and(|h| h > 0.0 && h <= 470.0)
    );
    let room = view(&ws);
    assert!(room.find("Copy one-use invite").unwrap() < room.find("Earlier message").unwrap());
    ws.send(PANEL, PANEL, map([("invite", "g".into())]));
    let invitation = sent(&mut ws, "note");
    assert_eq!(invitation.get("note"), Some(&"invite".into()));
    assert_eq!(invitation.get("generation"), Some(&"g".into()));
    ws.send(
        "provider:chat",
        PANEL,
        map([("generation", "g".into()), ("copied", true.into())]),
    );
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

/// Measures `simple-bar` updates (panel closed), an 8-person shared note, and
/// a full 8-person / 32-message (~8 KiB) group room as host. Run by hand:
/// `cargo test --locked --release -p moonframe-core --lib shared_note_and_group_room_cost -- --ignored --nocapture`
#[test]
#[ignore = "manual timing benchmark for shared-note and full group room views"]
fn shared_note_and_group_room_cost() {
    use std::time::{Duration, Instant};

    const WARMUP: usize = 30;
    const ROUNDS: usize = 300;

    let report = |label: &str, mut samples: Vec<Duration>| {
        samples.sort();
        let p50 = samples[samples.len() / 2];
        let p95 = samples[samples.len() * 95 / 100];
        let p99 = samples[samples.len() * 99 / 100];
        println!("{label}: p50 {p50:?}, p95 {p95:?}, p99 {p99:?}");
    };

    let make_service = |round: usize| {
        let Data::Map(mut service) = crate::tests::simple_copies::service(&[]) else {
            panic!()
        };
        if let Some(Data::List(chats)) = service.get_mut("chats")
            && let Some(Data::Map(chat)) = chats.first_mut()
        {
            chat.insert(
                "view".into(),
                map([
                    ("status", "idle".into()),
                    ("auto_accept", false.into()),
                    ("answered", true.into()),
                    ("reply", format!("reply {round}").into()),
                    ("mode", map([("free", false.into())])),
                ]),
            );
        }
        service.insert("shared_notes".into(), true.into());
        service.insert("group_chat".into(), true.into());
        service.insert("alternate_relay".into(), true.into());
        service.insert("live_links".into(), map([("a", true.into())]));
        Data::Map(service)
    };

    // 1. Panel closed: `simple-bar` rebuild on `app.chat` updates.
    {
        let (_dir, mut ws) = simple(&Entries::default());
        let (to, msg) = ws
            .agent_command(SHELL, "show_chat", Some("1:a"), false)
            .unwrap();
        ws.send(&to, &to, msg);
        ws.set_host("chat", make_service(0));
        let mut samples = Vec::with_capacity(ROUNDS);
        for round in 0..WARMUP + ROUNDS {
            let service = make_service(round + 1);
            let started = Instant::now();
            ws.set_host("chat", service);
            if round >= WARMUP {
                samples.push(started.elapsed());
            }
        }
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        report("simple-bar idle update (panel closed)", samples);
    }

    // 2. Shared note open with 8 participants and live text frames.
    {
        let (_dir, mut ws) = simple(&Entries::default());
        let (to, msg) = ws
            .agent_command(SHELL, "show_chat", Some("1:a"), false)
            .unwrap();
        ws.send(&to, &to, msg);
        ws.set_host("chat", make_service(0));
        ws.send(PANEL, PANEL, "toggle".into());
        ws.send("provider:chat", PANEL, map([("suggested", "Anna".into())]));
        ws.send(PANEL, PANEL, "start".into());
        ws.send("provider:chat", PANEL, map([("opening", "n1".into())]));
        let note_frame = |round: usize| {
            let people = (0..8)
                .map(|id| {
                    map([
                        ("id", Data::Integer(id)),
                        ("name", format!("Person {id}").into()),
                        ("caret", Data::Integer((id * 10 + round as i64) % 200)),
                    ])
                })
                .collect();
            map([
                ("generation", "n1".into()),
                (
                    "frame",
                    map([
                        ("me", Data::Integer(0)),
                        (
                            "text",
                            format!(
                                "Shared itinerary note revision {round}: {}",
                                "a".repeat(240)
                            )
                            .into(),
                        ),
                        ("revision", Data::Integer(round as i64 + 1)),
                        ("people", Data::List(people)),
                    ]),
                ),
            ])
        };
        let mut samples = Vec::with_capacity(ROUNDS);
        for round in 0..WARMUP + ROUNDS {
            let frame = note_frame(round);
            let started = Instant::now();
            ws.send("provider:chat", PANEL, frame);
            if round >= WARMUP {
                samples.push(started.elapsed());
            }
        }
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        report("shared-note frame (8 people)", samples);
    }

    // 3. Full group room: 8 participants, 32 retained messages (~8 KiB), host controls.
    {
        let (_dir, mut ws) = simple(&Entries::default());
        let (to, msg) = ws
            .agent_command(SHELL, "show_chat", Some("1:a"), false)
            .unwrap();
        ws.send(&to, &to, msg);
        ws.set_host("chat", make_service(0));
        ws.send(PANEL, PANEL, "toggle".into());
        if !format!("{:?}", ws.slot(PANEL).unwrap().view().unwrap()).contains("Start group chat") {
            return;
        }
        ws.send("provider:chat", PANEL, map([("suggested", "Anna".into())]));
        ws.send(PANEL, PANEL, "group".into());
        ws.send("provider:chat", PANEL, map([("opening", "g1".into())]));
        let body = "Planning the train itinerary and hotel check-in details for Friday. ".repeat(3);
        let group_frame = |round: usize| {
            let people = (0..8)
                .map(|id| {
                    let role = if id == 0 {
                        "ask"
                    } else if id % 3 == 0 {
                        "view"
                    } else if id % 2 == 0 {
                        "ask"
                    } else {
                        "chat"
                    };
                    map([
                        ("id", Data::Integer(id)),
                        ("name", format!("Person {id}").into()),
                        ("role", role.into()),
                    ])
                })
                .collect();
            let messages = (0..32)
                .map(|i| {
                    let delivery = match i % 4 {
                        0 => "pending",
                        1 => "submitted",
                        2 => "declined",
                        _ => "discussion",
                    };
                    map([
                        ("id", Data::Integer((round * 32 + i + 1) as i64)),
                        ("author", Data::Integer((i % 8) as i64)),
                        ("name", format!("Person {}", i % 8).into()),
                        ("text", format!("#{round}-{i}: {body}").into()),
                        ("delivery", delivery.into()),
                    ])
                })
                .collect();
            map([
                ("generation", "g1".into()),
                (
                    "frame",
                    map([
                        ("me", Data::Integer(0)),
                        ("people", Data::List(people)),
                        ("messages", Data::List(messages)),
                    ]),
                ),
            ])
        };
        let mut frame_samples = Vec::with_capacity(ROUNDS);
        for round in 0..WARMUP + ROUNDS {
            let frame = group_frame(round);
            let started = Instant::now();
            ws.send("provider:chat", PANEL, frame);
            if round >= WARMUP {
                frame_samples.push(started.elapsed());
            }
        }
        let mut compose_samples = Vec::with_capacity(ROUNDS);
        for round in 0..WARMUP + ROUNDS {
            let msg = map([
                ("msg", "compose".into()),
                ("value", format!("Draft message {round}").into()),
            ]);
            let started = Instant::now();
            ws.send(PANEL, PANEL, msg);
            if round >= WARMUP {
                compose_samples.push(started.elapsed());
            }
        }
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        report("group-room frame (8 people, 32 messages)", frame_samples);
        report("group-room compose keystroke (full room)", compose_samples);
    }
}
