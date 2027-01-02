//! Simple's `console-window` and the page that connects what fills it: what
//! each asks the `events` provider, and what it shows of the answer.
use super::*;

const CONSOLE: &str = "shell/console-window#c";
const SOURCES: &str = "shell/event-sources#s";

fn open(view: &str) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        &format!("return mod {{ view = function() return {view} end }}"),
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = [
        root.join("app"),
        root.join("apps/simple"),
        user.path().to_owned(),
    ];
    let ws = Workspace::open(crate::Roots::new(roots), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (user, ws)
}

fn console(look: &str) -> (tempfile::TempDir, Workspace) {
    open(&format!(
        r#"(use "console-window") {{ id = "c", look = "{look}", clock = {{ zone = 0, day = 20600 }} }}"#
    ))
}

/// What `from` sent, and to whom, in turn.
fn sent(ws: &mut Workspace, from: &str) -> Vec<(String, String)> {
    let all = ws.take_outbox().into_iter();
    all.filter(|(_, sender, _)| sender == from)
        .map(|(to, _, msg)| (to, format!("{msg:?}")))
        .collect()
}

fn shown(ws: &Workspace, slot: &str) -> String {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    format!("{:?}", ws.slot(slot).unwrap().view().unwrap())
}

fn text(pairs: &[(&'static str, &str)]) -> Vec<(&'static str, Data)> {
    pairs
        .iter()
        .map(|(key, value)| (*key, (*value).into()))
        .collect()
}

fn log() -> Data {
    let at = |mut fields: Vec<(&'static str, Data)>, key: &'static str| {
        fields.push((key, Data::Number(1_779_840_000.0)));
        Data::map(fields)
    };
    let fail = [
        ("source", "gh"),
        ("state", "fail"),
        ("title", "shop main"),
        ("thing", "acme/shop/main"),
        ("text", "CI failed"),
        ("url", "https://github.com/acme/shop/actions/runs/1"),
    ];
    let mut problem = text(&fail);
    problem.extend([
        ("id", "gh/acme/shop/main".into()),
        ("members", Data::List(vec![])),
        ("past", Data::List(vec![])),
        ("count", Data::Number(1.0)),
    ]);
    let mut line = text(&fail);
    line.extend([("id", "gh:1:1".into()), ("times", Data::Number(1.0))]);
    let source = Data::map(text(&[
        ("id", "gh"),
        ("kind", "github"),
        ("title", "GitHub"),
        ("status", "live"),
    ]));
    Data::map([
        ("state", "ready".into()),
        ("now", Data::Number(1_779_843_600.0)),
        ("problems", Data::List(vec![at(problem, "since")])),
        ("lines", Data::List(vec![at(line, "at")])),
        ("sources", Data::List(vec![source])),
    ])
}

fn hear(ws: &mut Workspace, events: Data) {
    ws.send("provider:events", CONSOLE, Data::map([("events", events)]));
}

#[test]
fn a_console_says_where_the_question_stands_and_keeps_no_event() {
    let (_user, mut ws) = console("page");
    let asked = sent(&mut ws, CONSOLE);
    assert!(
        asked[0].0 == "events" && asked[0].1.contains("show"),
        "{asked:?}"
    );
    for (state, says) in [
        ("asking", "May this window read your events?"),
        ("refused", "until you allow it"),
        ("off", "You turned this window off"),
        ("empty", "Settings, Connections, Add"),
    ] {
        hear(&mut ws, Data::map(text(&[("state", state)])));
        assert!(shown(&ws, CONSOLE).contains(says), "{state}");
    }
    hear(&mut ws, log());
    assert!(shown(&ws, CONSOLE).contains("1 problem"));
    // Its state is saved to disk, where nothing of the log belongs.
    let state = format!("{:?}", ws.slot(CONSOLE).unwrap().state().unwrap());
    assert!(
        !state.contains("shop") && !state.contains("CI failed"),
        "{state}"
    );
}

#[test]
fn a_problem_opens_snoozes_and_goes_to_the_web() {
    let (_user, mut ws) = console("page");
    hear(&mut ws, log());
    sent(&mut ws, CONSOLE);
    let press = |ws: &mut Workspace, msg: Data| {
        ws.send("shell", CONSOLE, msg);
        sent(ws, CONSOLE)
    };
    press(&mut ws, Data::map([("nth", Data::Number(1.0))]));
    assert!(shown(&ws, CONSOLE).contains("snooze a day"));
    let snoozed = press(&mut ws, "snooze".into());
    assert!(snoozed[0].0 == "events" && snoozed[0].1.contains("gh/acme/shop/main"));
    press(&mut ws, "web".into());
    let web = format!("{:?}", ws.take_requests());
    assert!(web.contains("actions/runs/1"), "{web}");
    press(&mut ws, "escape".into());
    press(&mut ws, "find".into());
    let words = press(
        &mut ws,
        Data::map(text(&[("msg", "words"), ("value", "shop")])),
    );
    assert!(words[0].1.contains("shop"));
}

#[test]
fn a_panel_and_a_board_draw_the_same_log() {
    for look in ["side", "board"] {
        let (_user, mut ws) = console(look);
        hear(&mut ws, log());
        let drawn = shown(&ws, CONSOLE);
        assert!(drawn.contains("shop") || look == "side", "{look}: {drawn}");
        assert!(drawn.contains("CONSOLE"), "{look}");
    }
}

#[test]
fn connecting_shows_an_address_and_saves_none_of_it() {
    let (_user, mut ws) = open(r#"(use "event-sources") { id = "s" }"#);
    let watch = sent(&mut ws, SOURCES);
    assert!(watch[0].0 == "events" && watch[0].1.contains("watch"));
    assert!(shown(&ws, SOURCES).contains("GitHub Actions"));
    let say = |ws: &mut Workspace, from: &str, msg: Data| {
        ws.send(from, SOURCES, msg);
        sent(ws, SOURCES)
    };
    say(&mut ws, "shell", Data::map(text(&[("kind", "github")])));
    // Nothing goes out without a repository.
    assert!(say(&mut ws, "shell", "add".into()).is_empty());
    assert!(shown(&ws, SOURCES).contains("Repositories is needed"));
    say(
        &mut ws,
        "shell",
        Data::map(text(&[("field", "repos"), ("value", "acme/shop")])),
    );
    let added = say(&mut ws, "shell", "add".into());
    assert!(
        added[0].0 == "events" && added[0].1.contains("acme/shop"),
        "{added:?}"
    );
    let setup = Data::map(text(&[
        ("id", "gh"),
        ("kind", "github"),
        ("url", "https://relay.test/hooks/x"),
        ("secret", "a-secret"),
    ]));
    let connect = Data::map([
        ("sources", Data::List(vec![])),
        ("github", true.into()),
        ("setup", setup),
    ]);
    say(
        &mut ws,
        "provider:events",
        Data::map([("reply", "events".into()), ("ok", true.into())]),
    );
    say(
        &mut ws,
        "provider:events",
        Data::map([("connect", connect)]),
    );
    let drawn = shown(&ws, SOURCES);
    assert!(drawn.contains("relay.test") && drawn.contains("a-secret"));
    let state = format!("{:?}", ws.slot(SOURCES).unwrap().state().unwrap());
    assert!(
        !state.contains("relay.test") && !state.contains("a-secret") && !state.contains("acme"),
        "{state}"
    );
}

#[test]
fn a_grafana_at_home_is_reached_only_once_the_app_says_so() {
    let (_user, mut ws) = open(r#"(use "event-sources") { id = "s" }"#);
    sent(&mut ws, SOURCES);
    let say = |ws: &mut Workspace, msg: Data| {
        ws.send("shell", SOURCES, msg);
        format!("{:?}{:?}", ws.take_requests(), ws.take_outbox())
    };
    say(&mut ws, Data::map(text(&[("kind", "grafana")])));
    say(
        &mut ws,
        Data::map(text(&[
            ("field", "base"),
            ("value", "http://grafana.home:3000"),
        ])),
    );
    let first = say(&mut ws, "add".into());
    assert!(!first.contains("\"via\""), "{first}");
    let then = say(&mut ws, Data::map([("granted", true.into())]));
    assert!(then.contains("grafana.home"), "{then}");
}
