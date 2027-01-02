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

/// Simple with its note panel open, allowed to check guests with GitHub.
fn with_accounts() -> (tempfile::TempDir, crate::Workspace) {
    let (dir, mut ws) = simple(&Entries::default());
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    let Data::Map(mut service) = crate::tests::simple_copies::service(&[]) else {
        panic!("expected a service")
    };
    service.insert("shared_notes".into(), true.into());
    service.insert("note_accounts".into(), true.into());
    ws.set_host("chat", Data::Map(service));
    ws.send(PANEL, PANEL, "toggle".into());
    ws.send("provider:chat", PANEL, map([("suggested", "Anna".into())]));
    ws.take_outbox();
    (dir, ws)
}

fn told<const N: usize>(
    ws: &mut crate::Workspace,
    kind: &'static str,
    fields: [(&'static str, Data); N],
) {
    let msg = map([("generation", "one".into()), (kind, map(fields))]);
    ws.send("provider:chat", PANEL, msg);
}

fn shown(ws: &crate::Workspace) -> String {
    format!("{:?}", ws.slot(PANEL).unwrap().view().unwrap())
}

fn person(id: i64, name: &str, login: Option<&str>) -> Data {
    map([
        ("id", Data::Integer(id)),
        ("name", name.to_owned().into()),
        (
            "login",
            login.map_or(Data::Nil, |login| login.to_owned().into()),
        ),
    ])
}

#[test]
fn a_host_invites_one_account_and_answers_who_else_turns_up() {
    let (_dir, mut ws) = with_accounts();
    ws.send(PANEL, PANEL, "start".into());
    ws.take_outbox();
    ws.send("provider:chat", PANEL, map([("opening", "one".into())]));
    let people = vec![
        person(0, "Anna", None),
        person(1, "Maya", Some("maya")),
        person(2, "Leo", None),
    ];
    told(&mut ws, "frame", [
        ("me", Data::Integer(0)),
        ("text", "".into()),
        ("revision", Data::Integer(0)),
        ("people", Data::List(people)),
    ]);
    // Only the checked name carries a mark.
    assert_eq!(shown(&ws).matches("Checked with GitHub").count(), 1);

    let invite = || map([("invite", "one".into())]);
    ws.send(PANEL, PANEL, invite());
    assert!(ws.take_outbox().is_empty(), "nobody was named");
    ws.send(
        PANEL,
        PANEL,
        map([("msg", "login".into()), ("value", " @maya ".into())]),
    );
    ws.send(PANEL, PANEL, invite());
    assert_eq!(sent(&mut ws, "note").get("account"), Some(&"maya".into()));
    ws.send(
        "provider:chat",
        PANEL,
        map([
            ("generation", "one".into()),
            ("copied", false.into()),
            ("why", "No person on GitHub has that username.".into()),
        ]),
    );
    assert!(shown(&ws).contains("No person on GitHub"));
    // The switch sends just this.
    assert!(shown(&ws).contains("invitees"));
    ws.send(PANEL, PANEL, map([("invitees", "anyone".into())]));
    ws.send(PANEL, PANEL, invite());
    assert!(matches!(
        sent(&mut ws, "note").get("account"),
        None | Some(Data::Nil)
    ));

    told(&mut ws, "knock", [
        ("id", Data::Integer(3)),
        ("name", "Sam".into()),
        ("login", "sam".into()),
        ("invited", "maya".into()),
    ]);
    assert!(shown(&ws).contains("Sam wants to join"));
    assert!(shown(&ws).contains("1 waiting to join"));
    ws.send(
        PANEL,
        PANEL,
        map([("answer", Data::Integer(3)), ("allow", true.into())]),
    );
    let answer = sent(&mut ws, "note");
    assert_eq!(answer.get("note"), Some(&"admit".into()));
    assert_eq!(answer.get("allow"), Some(&true.into()));
    ws.send(
        "provider:chat",
        PANEL,
        map([
            ("generation", "one".into()),
            ("knock_ended", Data::Integer(3)),
        ]),
    );
    assert!(!shown(&ws).contains("Sam wants to join"));
    ws.send(PANEL, PANEL, map([("remove", Data::Integer(2))]));
    assert_eq!(sent(&mut ws, "note").get("id"), Some(&Data::Integer(2)));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_guest_signs_in_at_the_door_and_sees_what_the_host_says() {
    let (_dir, mut ws) = with_accounts();
    let join = |ws: &mut crate::Workspace| {
        ws.send(
            PANEL,
            PANEL,
            map([("msg", "join".into()), ("value", "link".into())]),
        );
        ws.take_outbox();
        ws.send("provider:chat", PANEL, map([("opening", "one".into())]));
    };
    let ask = |ws: &mut crate::Workspace| sent(ws, "note").get("ask").cloned();
    join(&mut ws);
    // Invited by account: straight to GitHub, with nothing to choose.
    told(&mut ws, "door", [
        ("at", "welcome".into()),
        ("host", "Anna".into()),
        ("account", "maya".into()),
    ]);
    assert_eq!(ask(&mut ws), Some("sign_in".into()));
    told(&mut ws, "door", [
        ("at", "code".into()),
        ("code", "WDJB-MJHT".into()),
    ]);
    assert!(shown(&ws).contains("Check it"));
    told(&mut ws, "door", [
        ("at", "wrong".into()),
        ("login", "sam".into()),
    ]);
    assert!(shown(&ws).contains("This invite is for @maya."));
    ws.send(PANEL, PANEL, map([("door", "knock".into())]));
    assert_eq!(ask(&mut ws), Some("knock".into()));
    told(&mut ws, "door", [("at", "asking".into())]);
    assert!(shown(&ws).contains("Waiting for Anna"));
    told(&mut ws, "door", [("at", "refused".into())]);
    ws.send(
        "provider:chat",
        PANEL,
        map([("generation", "one".into()), ("ended", true.into())]),
    );
    assert!(
        shown(&ws).contains("let you in"),
        "the answer outlives the connection"
    );
    ws.send(PANEL, PANEL, "door-close".into());
    assert!(!shown(&ws).contains("let you in"));
    assert!(ws.take_outbox().is_empty());

    // For anyone: a name will do, and one click asks once.
    join(&mut ws);
    told(&mut ws, "door", [
        ("at", "welcome".into()),
        ("host", "Anna".into()),
    ]);
    assert!(ws.take_outbox().is_empty());
    assert!(shown(&ws).contains("Join as Anna, not checked"));
    ws.send(PANEL, PANEL, map([("door", "name".into())]));
    assert_eq!(ask(&mut ws).unwrap().get("name"), Some(&"Anna".into()));
    told(&mut ws, "door", [
        ("at", "code".into()),
        ("code", "WDJB-MJHT".into()),
    ]);
    ws.send(PANEL, PANEL, map([("cancel", true.into())]));
    assert_eq!(sent(&mut ws, "note").get("note"), Some(&"stop".into()));
    assert!(!shown(&ws).contains("Check it"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
