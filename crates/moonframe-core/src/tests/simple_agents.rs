//! Simple's app Agents (`examples/simple/mods/agents`): the map of sessions,
//! what it asks of its providers and what it draws of what the map tells.
use {
    super::{
        simple_plugins::{simple_with, sized},
        *,
    },
    crate::SHELL,
};

const RAIL: &str = "shell/app-rail#rail";
const MAP: &str = "agents#shown";

fn map(entries: &[(&str, Data)]) -> Data {
    Data::map(
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone())),
    )
}

fn row(id: &str, title: &str, working: bool) -> Data {
    map(&[
        ("id", id.into()),
        ("title", title.into()),
        ("project", "notes".into()),
        ("app", "Claude Code".into()),
        ("host", "This Mac".into()),
        ("color", "#5fb4ee".into()),
        ("working", working.into()),
        ("since", Data::Integer(240)),
    ])
}

fn now(detail: Data) -> Data {
    let group = map(&[
        ("key", "notes".into()),
        ("seconds", Data::Integer(7200)),
        ("working", Data::Integer(1)),
    ]);
    let now = map(&[
        ("clock", "Thu 9:08 PM".into()),
        ("live", true.into()),
        ("working_count", Data::Integer(1)),
        (
            "working",
            Data::List(vec![row("past:claude:one", "Tidy the index", true)]),
        ),
        (
            "recent",
            Data::List(vec![row("claude:two", "Read the links", false)]),
        ),
        ("groups", Data::List(vec![group])),
        ("seconds", Data::Integer(7200)),
        ("detail", detail),
    ]);
    map(&[("now", now)])
}

/// Simple with the app Agents open, in a build that has the map.
fn open() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple_with(&[], &["agent-map"]);
    ws.set_host("runs", map(&[("available", true.into())]));
    sized(&mut ws, 1280, 800);
    assert!(ws.slot(RAIL).is_none(), "no app, no bar");
    tell(&mut ws, SHELL, &[("activity", "agents".into())]);
    ws.take_outbox();
    (dir, ws)
}

fn tell(ws: &mut Workspace, to: &str, msg: &[(&str, Data)]) {
    ws.send(to, to, map(msg));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn drawn(ws: &Workspace) -> String {
    ws.view_tree(MAP, &|_| true, &|_, _| None).unwrap().lines()
}

/// The one message sent to `provider`, whose settings list its sender.
fn asked(ws: &mut Workspace, provider: &str) -> Data {
    let settings = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../examples/simple/providers/{provider}/provider.toml"
    ));
    let settings = fs::read_to_string(settings).unwrap();
    let mut asked: Vec<Data> = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == provider)
        .map(|(_, from, msg)| {
            let listed = settings
                .lines()
                .any(|line| line.starts_with("readers") && line.contains(&format!("\"{from}\"")));
            assert!(listed, "{provider} does not list {from}");
            msg
        })
        .collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    asked.remove(0)
}

#[test]
fn it_is_in_the_bar_only_while_open_unless_kept() {
    let (_dir, mut ws) = open();
    assert!(ws.slot(RAIL).is_some());
    assert!(ws.slot(MAP).is_some());
    tell(&mut ws, SHELL, &[("activity", false.into())]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    assert!(matches!(state.get("app"), None | Some(Data::Nil)));
}

#[test]
fn the_logs_are_read_only_once_the_map_is_drawn() {
    let (_dir, mut ws) = open();
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != "runs"));
    tell(&mut ws, MAP, &[("look", "first".into())]);
    let look = asked(&mut ws, "runs");
    assert_eq!(look.get("look"), Some(&true.into()));
}

#[test]
fn it_shows_what_the_map_tells_and_carries_a_session_on() {
    let (_dir, mut ws) = open();
    let runs = map(&[("board", Data::List(vec!["{}".into()]))]);
    tell(&mut ws, MAP, &[("runs", runs)]);
    ws.send(MAP, MAP, now(Data::Nil));
    let lists = drawn(&ws);
    for text in [
        "Tidy the index",
        "Read the links",
        "notes",
        "2h 0m",
        "Thu 9:08 PM",
    ] {
        assert!(lists.contains(text), "no {text} in {lists}");
    }
    let one = map(&[
        ("row", row("past:claude:one", "Tidy the index", true)),
        ("seconds", Data::Integer(3000)),
        ("started", "Thu 8:00 PM".into()),
        ("messages", Data::Integer(2)),
        (
            "children",
            Data::List(vec![row("claude:two", "Read the links", false)]),
        ),
        ("children_count", Data::Integer(1)),
        ("with", Data::List(Vec::new())),
    ]);
    ws.send(MAP, MAP, now(one));
    assert!(drawn(&ws).contains("Carry On Here"), "{}", drawn(&ws));
    ws.take_outbox();
    tell(&mut ws, MAP, &[("carry_on", "past:claude:one".into())]);
    let on = asked(&mut ws, "past");
    let on = on.get("carry_on").unwrap();
    assert_eq!(on.get("app"), Some(&"claude".into()));
    assert_eq!(on.get("session"), Some(&"one".into()));
}

#[test]
fn no_title_is_kept_in_what_is_saved() {
    let (_dir, mut ws) = open();
    let board = Data::List(vec!["{\"title\":\"Tidy the index\"}".into()]);
    tell(&mut ws, MAP, &[("runs", map(&[("board", board)]))]);
    ws.send(MAP, MAP, now(Data::Nil));
    let state = ws.slot(MAP).unwrap().state().unwrap().unwrap();
    assert!(!format!("{state:?}").contains("Tidy"), "{state:?}");
}
