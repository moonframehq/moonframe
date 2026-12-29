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
