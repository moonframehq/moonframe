//! Simple's app Agents (`examples/plugins/agents/mods/agents`): the map of sessions,
//! what it asks of its providers and what it draws of what the map tells.
use {
    super::{simple_plugins::sized, *},
    crate::{AppLayer, Roots, SHELL},
};

mod search;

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
    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        [
            root.join("examples/projects"),
            root.join("examples/plugins/agents"),
        ],
        Some(app),
        None,
        dir.path().join("user"),
    );
    let built = [("agent-map".to_owned(), true)].into_iter().collect();
    let mut ws = Workspace::open_with_capabilities(roots, false, None, built);
    ws.take_outbox();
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
    let plugin = match provider {
        "runs" => "agents",
        "past" => "past-chats",
        other => panic!("unexpected provider {other}"),
    };
    let settings = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../examples/plugins/{plugin}/providers/{provider}/provider.toml"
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
fn computers_are_offered_only_where_there_are_several() {
    let (_dir, mut ws) = open();
    let runs = |hosts: i64| {
        map(&[
            ("board", Data::List(vec!["{}".into()])),
            ("hosts", Data::Integer(hosts)),
        ])
    };
    tell(&mut ws, MAP, &[("runs", runs(1))]);
    ws.send(MAP, MAP, now(Data::Nil));
    assert!(!drawn(&ws).contains("Computers"));
    tell(&mut ws, MAP, &[("runs", runs(3))]);
    assert!(drawn(&ws).contains("Computers"), "{}", drawn(&ws));
    // Picked, it stays when the others are gone.
    tell(&mut ws, MAP, &[("group", "host".into())]);
    tell(&mut ws, MAP, &[("runs", runs(1))]);
    assert!(drawn(&ws).contains("Computers"));
}

#[test]
fn the_speed_goes_round_and_reaches_the_map() {
    let (_dir, mut ws) = open();
    tell(&mut ws, MAP, &[("playing", true.into())]);
    for speed in [2, 5, 10, 1] {
        tell(&mut ws, MAP, &[("speed", Data::Integer(speed))]);
        let lines = drawn(&ws);
        assert!(lines.contains(&format!("{speed}×")), "{lines}");
        let state = ws.slot(MAP).unwrap().state().unwrap().unwrap();
        assert_eq!(state.get("playing"), Some(&true.into()), "it plays on");
    }
    tell(&mut ws, MAP, &[("speed", Data::Integer(7))]);
    assert!(drawn(&ws).contains("1×"), "only those offered");
}

#[test]
fn a_video_is_made_where_the_user_says_and_shown_as_it_goes() {
    let (_dir, mut ws) = open();
    // Only a Mac makes one.
    ws.set_window(crate::WindowState {
        size: Some((1280, 800)),
        platform: crate::Platform::Macos,
        ..Default::default()
    });
    // The state of the app's video, as the map is asked for it.
    let film = |ws: &Workspace| {
        let state = ws.slot(MAP).unwrap().state().unwrap().unwrap();
        state.get("film").cloned().unwrap_or(Data::Nil)
    };
    let runs = map(&[("board", Data::List(vec!["{}".into()]))]);
    tell(&mut ws, MAP, &[("runs", runs)]);
    ws.send(MAP, MAP, now(Data::Nil));
    tell(&mut ws, MAP, &[("share", true.into())]);
    assert!(drawn(&ws).contains("Save Video Without Names…"));
    ws.take_requests();
    tell(&mut ws, MAP, &[("save_film", "nameless".into())]);
    assert!(!drawn(&ws).contains("Save Video"), "the menu closes");
    let requests = ws.take_requests();
    let [(_, crate::Request::Pick(pick))] = &requests[..] else {
        panic!("{requests:?}");
    };
    // Closed, the panel changes nothing.
    ws.send(MAP, MAP, pick.answer(None));
    assert_eq!(film(&ws), Data::Nil);
    ws.send(MAP, MAP, pick.answer(Some(vec!["/out/Agents.mp4".into()])));
    let asked = film(&ws);
    assert_eq!(asked.get("to"), Some(&"/out/Agents.mp4".into()));
    assert_eq!(asked.get("names"), Some(&false.into()));
    let seq = asked.get("seq").unwrap().clone();
    let hear = |what: &str, value: Data| map(&[(what, value), ("seq", seq.clone())]);
    tell(&mut ws, MAP, &[(
        "film",
        hear("progress", Data::Number(0.42)),
    )]);
    let lines = drawn(&ws);
    assert!(
        lines.contains("Making Agents.mp4") && lines.contains("42%"),
        "{lines}"
    );
    // What an earlier one says is not about this one.
    let other = map(&[("path", "/out/old.mp4".into()), ("seq", Data::Integer(99))]);
    tell(&mut ws, MAP, &[("film", other)]);
    assert!(drawn(&ws).contains("Making Agents.mp4"));
    tell(&mut ws, MAP, &[(
        "film",
        hear("path", "/out/Agents.mp4".into()),
    )]);
    assert!(drawn(&ws).contains("Agents.mp4 is saved"), "{}", drawn(&ws));
    tell(&mut ws, MAP, &[(
        "film",
        hear("error", "the disk is full".into()),
    )]);
    assert!(drawn(&ws).contains("the disk is full"));
    tell(&mut ws, MAP, &[("drop_film", true.into())]);
    assert_eq!(film(&ws), Data::Nil);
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
