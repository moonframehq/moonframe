//! Simple's update button (`apps/simple/components/update-button`) in its
//! two bars: the room its card asks for, and when it shows.
use {
    super::{
        simple_plugins::{simple, sized},
        *,
    },
    crate::{Request, Room, SHELL, Update},
};

const BUTTON: &str = "shell/update-button#update";

fn offer(ws: &mut Workspace) {
    publish(ws, "offered");
}

fn publish(ws: &mut Workspace, step: &str) {
    let update = Data::map([
        ("step", step.into()),
        ("version", "2.0.0".into()),
        ("page", "https://example.com".into()),
        ("installs", true.into()),
        ("notes", Data::List(vec!["Faster".into(), "Safer".into()])),
    ]);
    ws.set_host("update", update);
}

fn is_open(ws: &Workspace) -> bool {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let state = ws.slot(BUTTON).unwrap().state().unwrap().unwrap();
    state.get("open") == Some(&Data::Bool(true))
}

#[test]
fn a_launcher_makes_room_for_the_card_and_takes_it_back() {
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 680, 184);
    offer(&mut ws);
    ws.take_requests();
    ws.send(SHELL, BUTTON, "toggle".into());
    assert!(is_open(&ws));
    let asked = ws.take_requests();
    assert!(
        matches!(asked[..], [(_, Request::Grow(Room::AtLeast { height, .. }))] if height >= 400.0),
        "{asked:?}"
    );

    // An install failed: nothing is offered, and nothing stays open.
    ws.send("app:update", BUTTON, "ended".into());
    assert!(!is_open(&ws));
    let asked = ws.take_requests();
    assert!(
        matches!(asked[..], [(_, Request::Grow(Room::Back))]),
        "{asked:?}"
    );
}

#[test]
fn a_card_opened_while_downloading_has_room_for_the_notes_a_cancel_brings_back() {
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 680, 184);
    publish(&mut ws, "downloading");
    ws.take_requests();
    ws.send(SHELL, BUTTON, "toggle".into());
    assert!(is_open(&ws));
    let asked = ws.take_requests();
    assert!(
        matches!(asked[..], [(_, Request::Grow(Room::AtLeast { height, .. }))] if height >= 400.0),
        "{asked:?}"
    );
}

#[test]
fn an_app_s_bar_has_the_same_button() {
    let (dir, mut ws) = simple(&[]);
    let source = "return mod { tab = { title = 'Habits', props = { app = true } },
        view = function() return ui.text 'habits' end }";
    write(&dir.path().join("user"), "mods/window-7/main.luau", source);
    ws.reload();
    let chat = Data::map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-7".into()),
        ("status", "live".into()),
    ]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("chats", Data::List(vec![chat])),
        ]),
    );
    sized(&mut ws, 1100, 700);
    offer(&mut ws);
    ws.send(SHELL, BUTTON, "toggle".into());
    ws.take_requests();

    ws.send(SHELL, SHELL, Data::map([("activity", "window-7".into())]));
    sized(&mut ws, 1100, 700);
    let shell = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    assert_eq!(shell.get("app"), Some(&Data::from("window-7")));
    // Never away, so it didn't ask to draw again, and its card stays.
    assert!(is_open(&ws));
    let asked = ws.take_requests();
    assert!(
        !asked
            .iter()
            .any(|(_, request)| matches!(request, Request::Update(Update::Draw))),
        "{asked:?}"
    );
}

fn updated(ws: &mut Workspace) {
    let update = Data::map([
        ("step", "updated".into()),
        ("version", "2.0.0".into()),
        ("since", "1.9.0".into()),
        ("page", "https://example.com/releases".into()),
        ("installs", false.into()),
        ("notes", Data::List(vec![])),
        ("repo", "o/r".into()),
        ("tags", Data::List(vec!["apps-v".into(), "simple-v".into()])),
    ]);
    ws.set_host("update", update);
}

fn chat_service(ws: &mut Workspace, agent: &str, modes: &[&str]) {
    let choices = modes.iter().map(|id| Data::map([("id", (*id).into())]));
    let mode = Data::map([("choices", Data::List(choices.collect()))]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("default", agent.into()),
            ("agents", Data::List(vec![agent.into()])),
            (
                "controls",
                Data::map([(agent, Data::map([("mode", mode)]))]),
            ),
            ("chats", Data::List(vec![])),
        ]),
    );
}

fn saw(ws: &mut Workspace) -> bool {
    ws.take_requests()
        .iter()
        .any(|(_, request)| matches!(request, Request::Update(Update::Seen)))
}

/// The user sees a short question; where the diff is goes to the agent alone.
#[test]
fn what_s_new_asks_a_new_chat_with_a_note_for_its_agent() {
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 1100, 700);
    chat_service(&mut ws, "claude", &["bypassPermissions", "default"]);
    updated(&mut ws);
    ws.take_requests();
    ws.take_outbox();
    // No card to open: there is nothing to install.
    ws.send(SHELL, BUTTON, "toggle".into());
    assert!(!is_open(&ws));

    ws.send(SHELL, BUTTON, "ask".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(saw(&mut ws));
    let outbox = ws.take_outbox();
    let start = outbox
        .iter()
        .map(|(_, _, msg)| msg)
        .find(|msg| msg.get("start").is_some())
        .expect("a chat starts");
    assert_eq!(start.get("mode"), Some(&"default".into()));
    let Some(Data::String(context)) = start.get("context") else {
        panic!("{start:?}");
    };
    for part in [
        "`apps-v2.0.0` or `simple-v2.0.0`",
        "`apps-v1.9.0` or `simple-v1.9.0`",
        "https://api.github.com/repos/o/r/compare/",
    ] {
        assert!(context.contains(part), "{part}");
    }
    let talk = ws.slot("shell/agent-chat#talk-2").unwrap();
    let talk = talk.state().unwrap().unwrap();
    let prompt = talk
        .get("waiting")
        .and_then(|waiting| waiting.get("prompt"));
    assert_eq!(prompt, Some(&"What's new in Simple 2.0.0?".into()));

    // The next new chat is not told of it.
    ws.send(SHELL, SHELL, "new".into());
    let shell = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    assert_eq!(shell.get("aside"), None);
}

#[test]
fn what_s_new_can_be_put_away_without_a_chat() {
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 1100, 700);
    chat_service(&mut ws, "claude", &["bypassPermissions", "default"]);
    updated(&mut ws);
    ws.take_requests();
    ws.take_outbox();
    ws.send(SHELL, BUTTON, "seen".into());
    assert!(saw(&mut ws));
    assert!(
        !ws.take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("start").is_some())
    );
}

/// With no agent here the question waits, for the user to pick a computer that
/// has one: that agent has to know where to look too.
#[test]
fn what_s_new_tells_an_agent_on_another_computer_too() {
    const TALK: &str = "shell/agent-chat#talk-2";
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 1100, 700);
    let modes = ["full-access", "read-only"].map(|id| Data::map([("id", id.into())]));
    let mode = Data::map([("choices", Data::List(modes.to_vec()))]);
    let host = Data::map([
        ("id", "studio".into()),
        ("name", "Studio".into()),
        ("state", "ready".into()),
        ("agents", Data::List(vec!["codex".into()])),
        (
            "controls",
            Data::map([("codex", Data::map([("mode", mode)]))]),
        ),
    ]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("agents", Data::List(vec![])),
            ("chats", Data::List(vec![])),
            ("hosts", Data::List(vec![host])),
        ]),
    );
    updated(&mut ws);
    ws.send(SHELL, BUTTON, "ask".into());
    ws.send(TALK, TALK, Data::map([("machine", "studio".into())]));
    ws.take_outbox();
    let send = [
        ("msg", "send".into()),
        ("value", "What's new in Simple 2.0.0?".into()),
    ];
    ws.send(TALK, TALK, Data::map(send));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let outbox = ws.take_outbox();
    let mut starts = outbox.iter().map(|(_, _, msg)| msg);
    let start = starts.find(|msg| msg.get("start").is_some());
    let start = start.expect("a chat starts");
    assert_eq!(start.get("host"), Some(&"studio".into()));
    let modes = start.get("modes").and_then(|modes| modes.get("codex"));
    assert_eq!(modes, Some(&"read-only".into()));
    let Some(Data::String(context)) = start.get("context") else {
        panic!("{start:?}");
    };
    for part in ["another computer than the app", "`apps-v1.9.0`", "compare/"] {
        assert!(context.contains(part), "{part}");
    }
}

/// It reads what anyone whose change was merged wrote, so an agent with no
/// mode that asks gets one that can't act, not the one last picked.
#[test]
fn what_s_new_never_starts_an_agent_that_acts_unasked() {
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 1100, 700);
    chat_service(&mut ws, "codex", &["full-access", "read-only"]);
    updated(&mut ws);
    ws.take_outbox();
    ws.send(SHELL, BUTTON, "ask".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let outbox = ws.take_outbox();
    let mut starts = outbox.iter().map(|(_, _, msg)| msg);
    let start = starts.find(|msg| msg.get("start").is_some());
    let mode = start.expect("a chat starts").get("mode");
    assert_eq!(mode, Some(&"read-only".into()));
}
