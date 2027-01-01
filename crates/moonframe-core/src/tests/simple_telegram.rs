//! Connecting Telegram in Simple's Settings: its three steps, that the token
//! and the link are never saved, and who is asked about.
use {
    super::*,
    crate::{Roots, ViewAct},
};

const PAGE: &str = "settings-connections/connection-catalogue#page";
const SETUP: &str = "settings-connections/connection-catalogue#page/telegram-setup#telegram";
const LINK: &str = "https://t.me/alex_simple_bot?start=0f1e2d3c4b5a69788796a5b4c3d2e1f0";
const TOKEN: &str = "123456789:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn simple(connected: bool) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::new([
        root.join("app"),
        root.join("examples/projects"),
        root.join("apps/simple"),
        user.path().to_owned(),
    ]);
    let mut ws = Workspace::open(roots, false);
    let telegram = Data::map([("available", true.into()), ("connected", connected.into())]);
    ws.set_host("telegram", telegram);
    ws.take_outbox();
    (user, ws)
}

fn drawn(ws: &Workspace, slot: &str) -> String {
    format!("{:?}", ws.slot(slot).unwrap().view())
}

fn tell(ws: &mut Workspace, step: &str, more: Vec<(&str, Data)>) {
    let mut stands = vec![("step", step.into()), ("busy", false.into())];
    stands.extend(more);
    let told = Data::map([("telegram", Data::map(stands))]);
    ws.send("provider:telegram", PAGE, told);
}

fn sent(ws: &mut Workspace) -> Vec<Data> {
    let out = ws.take_outbox().into_iter();
    out.filter(|(to, ..)| to == "telegram")
        .map(|(.., msg)| msg)
        .collect()
}

fn open(ws: &mut Workspace) {
    ws.send(PAGE, PAGE, Data::map([("setup", true.into())]));
    assert_eq!(sent(ws), [Data::map([("look", true.into())])]);
}

#[test]
fn only_one_not_connected_is_offered() {
    let (_user, mut ws) = simple(false);
    assert!(drawn(&ws, PAGE).contains("Talk with your chats"));
    ws.set_host("telegram", Data::map([("connected", true.into())]));
    assert!(!drawn(&ws, PAGE).contains("Talk with your chats"));
    ws.set_host("telegram", Data::Nil);
    assert!(!drawn(&ws, PAGE).contains("Talk with your chats"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn the_token_goes_to_the_provider_and_is_not_kept() {
    let (_user, mut ws) = simple(false);
    open(&mut ws);
    tell(&mut ws, "bot", vec![]);
    let typed = Data::map([("msg", "token".into()), ("value", TOKEN.into())]);
    ws.send(SETUP, SETUP, typed);
    let state = format!("{:?}", ws.slot(SETUP).unwrap().state());
    assert!(!state.contains(TOKEN) && !drawn(&ws, SETUP).contains(TOKEN));
    ws.send(SETUP, SETUP, "connect".into());
    assert_eq!(sent(&mut ws), [Data::map([("connect", TOKEN.into())])]);
    // It is gone, so a second press sends nothing.
    ws.send(SETUP, SETUP, "connect".into());
    assert!(sent(&mut ws).is_empty());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn the_link_shows_and_is_not_saved() {
    let (_user, mut ws) = simple(false);
    open(&mut ws);
    tell(&mut ws, "pair", vec![
        ("bot", "@alex_simple_bot".into()),
        ("link", LINK.into()),
    ]);
    assert!(drawn(&ws, SETUP).contains(LINK));
    for slot in [PAGE, SETUP] {
        let state = format!("{:?}", ws.slot(slot).unwrap().state());
        assert!(!state.contains(LINK), "{slot}: {state}");
    }
    tell(&mut ws, "pair", vec![("expired", true.into())]);
    let view = drawn(&ws, SETUP);
    assert!(view.contains("ran out") && !view.contains(LINK));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_bot_that_cannot_be_read_is_tried_again_or_removed() {
    let (_user, mut ws) = simple(false);
    open(&mut ws);
    tell(&mut ws, "bot", vec![
        ("unread", true.into()),
        ("error", "The saved Telegram bot can't be read.".into()),
    ]);
    let view = drawn(&ws, SETUP);
    for shown in ["Try again", "Remove", "can't be read"] {
        assert!(view.contains(shown), "{shown}");
    }
    assert!(!view.contains("BotFather"));
    tell(&mut ws, "bot", vec![("unread", false.into())]);
    assert!(drawn(&ws, SETUP).contains("BotFather"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn the_yes_is_for_the_account_shown() {
    let (_user, mut ws) = simple(false);
    open(&mut ws);
    let person = Data::map([("id", "5550142317".into()), ("name", "Alex Martin".into())]);
    tell(&mut ws, "confirm", vec![("person", person)]);
    let view = drawn(&ws, SETUP);
    for shown in [
        "Alex Martin",
        "5550142317",
        "No username",
        "confirm",
        "refuse",
    ] {
        assert!(view.contains(shown), "{shown}");
    }
    tell(&mut ws, "done", vec![("bot", "@alex_simple_bot".into())]);
    assert!(drawn(&ws, SETUP).contains("Telegram is connected"));
    ws.send(SETUP, SETUP, "leave".into());
    assert!(drawn(&ws, PAGE).contains("Search apps and services"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn an_agent_sees_no_link_and_its_yes_asks_the_user_about_the_account() {
    const MOD: &str = "settings-connections";
    let (_user, mut ws) = simple(false);
    open(&mut ws);
    tell(&mut ws, "pair", vec![
        ("bot", "@alex_simple_bot".into()),
        ("link", LINK.into()),
    ]);
    let asked = |ws: &Workspace, control: &str| {
        let tree = ws.agent_tree(MOD, &|_| true, &|_, _| None).unwrap();
        let lines = tree.lines();
        assert!(
            !lines.contains("t.me") && !lines.contains("0f1e2d3c"),
            "{lines}"
        );
        let node = tree.nodes.iter().find(|node| node.name == control);
        let node = node.unwrap_or_else(|| panic!("{control}: {lines}"));
        ws.agent_target(MOD, &|_| true, &node.reference, &ViewAct::Click)
            .unwrap()
            .asks
            .unwrap()
    };
    for control in ["Copy link", "Open on this computer", "Back"] {
        assert!(asked(&ws, control).contains(control));
    }
    let person = Data::map([
        ("id", "5550142317".into()),
        ("name", "Alex Martin".into()),
        ("username", "alexmartin".into()),
    ]);
    tell(&mut ws, "confirm", vec![("person", person)]);
    let question = asked(&ws, "Yes, connect");
    for named in ["Alex Martin", "@alexmartin", "5550142317"] {
        assert!(question.contains(named), "{question}");
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
