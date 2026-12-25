//! Simple's item in the macOS menu bar
//! (`examples/simple/components/menu-bar-item`), and its switch in Settings.
use {
    super::{simple_plugins::simple, *},
    crate::{Command, Request, SHELL, StatusItem, WindowState},
};

const ITEM: &str = "shell/menu-bar-item#menu-bar";
const PAGE: &str = "settings-chats/chat-settings#page";

fn asks(ws: &mut Workspace, on: bool) {
    let service = Data::map([
        ("available", true.into()),
        ("chats", Data::List(vec![])),
        ("menu_bar", on.into()),
    ]);
    ws.set_host("chat", service);
    fine(ws);
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn hidden(ws: &mut Workspace, hidden: bool) {
    ws.set_window(WindowState {
        hidden,
        active: !hidden,
        ..WindowState::default()
    });
    ws.take_requests();
}

/// The commands a click on the line that sends `msg` runs.
fn click(ws: &mut Workspace, msg: &str) -> Vec<Command> {
    ws.send("app:status-item", ITEM, msg.into());
    fine(ws);
    let asked = ws.take_requests().into_iter();
    asked
        .filter_map(|(_, request)| match request {
            Request::Command(command) => Some(command),
            _ => None,
        })
        .collect()
}

fn listed(ws: &Workspace) -> bool {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    state.get("history") == Some(&true.into())
}

#[test]
fn it_is_in_the_menu_bar_only_while_asked_for() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, false);
    assert!(ws.slot(ITEM).is_none());
    ws.take_requests();
    asks(&mut ws, true);
    let shown = ws.take_requests().into_iter().any(|(from, request)| {
        from == ITEM && matches!(request, Request::StatusItem(StatusItem::Show(_)))
    });
    assert!(shown);
    // The app takes away the item of a component no window draws.
    asks(&mut ws, false);
    assert!(ws.slot(ITEM).is_none());
}

#[test]
fn it_opens_a_window_and_leaves_the_one_there_as_it_is() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, true);
    ws.send(SHELL, SHELL, "history".into());
    hidden(&mut ws, false);
    assert_eq!(click(&mut ws, "new-window"), [Command::NewWindow]);
    assert!(listed(&ws));
    assert_eq!(click(&mut ws, "show"), [Command::Activate]);
    assert!(listed(&ws));
}

#[test]
fn a_closed_window_comes_back_on_a_new_chat() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, true);
    ws.send(SHELL, SHELL, "history".into());
    hidden(&mut ws, true);
    // Show Simple has it back as it was.
    assert_eq!(click(&mut ws, "show"), [Command::Activate]);
    assert!(listed(&ws));
    assert_eq!(click(&mut ws, "new-window"), [Command::Activate]);
    assert!(!listed(&ws));
}

#[test]
fn settings_switches_it() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, false);
    ws.take_outbox();
    ws.send(PAGE, PAGE, Data::map([("menu_bar", true.into())]));
    fine(&ws);
    let sent = ws.take_outbox();
    assert!(
        sent.iter()
            .any(|(to, _, msg)| to == "chat" && msg.get("menu_bar") == Some(&true.into())),
        "{sent:?}"
    );
}
