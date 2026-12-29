//! Simple's `calendar-window` (`apps/simple`): what it asks the
//! `calendars` provider, and what it shows of the answer.
use super::*;

const CALENDAR: &str = "shell/calendar-window#c";

fn open() -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        r#"local calendar_window = use "calendar-window"
        return mod {
            view = function() return calendar_window { id = "c" } end,
        }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = [
        root.join("app"),
        root.join("examples/projects"),
        root.join("examples/plugins/calendars"),
        root.join("apps/simple"),
        user.path().to_owned(),
    ];
    let ws = Workspace::open(crate::Roots::new(roots), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (user, ws)
}

/// What it asked the provider, in turn.
fn asked(ws: &mut Workspace) -> Vec<Data> {
    let mut out = ws.take_outbox();
    out.retain(|(to, from, _)| to == "calendars" && from == CALENDAR);
    out.into_iter().map(|(_, _, msg)| msg).collect()
}

fn hear(ws: &mut Workspace, calendar: Data) {
    ws.send(
        "provider:calendars",
        CALENDAR,
        Data::map([("calendar", calendar)]),
    );
}

fn shown(ws: &Workspace) -> String {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    format!("{:?}", ws.slot(CALENDAR).unwrap().view().unwrap())
}

fn week() -> Data {
    let event = |id: &str, title: &str, all_day: bool| {
        Data::map([
            ("id", id.into()),
            ("day", "2026-12-23".into()),
            (
                "start",
                Data::Number(if all_day {
                    0.0
                } else {
                    6.5
                }),
            ),
            (
                "finish",
                Data::Number(if all_day {
                    24.0
                } else {
                    7.5
                }),
            ),
            ("title", title.into()),
            ("time", "6:30 – 7:30 AM".into()),
            ("calendar", "Home".into()),
            ("color", "#22c55e".into()),
            ("place", "The pool".into()),
            ("all_day", all_day.into()),
        ])
    };
    let day = Data::map([
        ("id", "2026-12-23".into()),
        ("label", "Wed 23".into()),
        ("today", true.into()),
    ]);
    Data::map([
        ("state", "ready".into()),
        ("title", "December 2026".into()),
        ("days", Data::List(vec![day])),
        (
            "events",
            Data::List(vec![
                event("e1", "Swimming", false),
                event("e2", "Birthday", true),
            ]),
        ),
    ])
}

#[test]
fn it_asks_for_the_week_and_shows_it() {
    let (_user, mut ws) = open();
    let first = asked(&mut ws);
    assert_eq!(first.len(), 1);
    let show = first[0].get("show").unwrap();
    assert_eq!(show.get("view"), Some(&"week".into()));
    assert_eq!(show.get("at").and_then(Data::as_f64), Some(0.0));

    hear(&mut ws, week());
    let view = shown(&ws);
    for text in ["Swimming", "Wed 23 · Birthday", "December 2026", "6 AM"] {
        assert!(view.contains(text), "{text}");
    }
    assert!(
        !view.contains("The pool"),
        "a short event has no room for it"
    );
    ws.send(CALENDAR, CALENDAR, Data::map([("select", "e1".into())]));
    assert!(shown(&ws).contains("The pool"));

    ws.send(CALENDAR, CALENDAR, Data::map([("step", 1.into())]));
    let next = asked(&mut ws);
    assert_eq!(
        next[0]
            .get("show")
            .unwrap()
            .get("at")
            .and_then(Data::as_f64),
        Some(1.0)
    );
}

#[test]
fn it_says_so_when_it_may_not_and_asks_again_only_when_told() {
    let (_user, mut ws) = open();
    asked(&mut ws);
    hear(&mut ws, Data::map([("state", "asking".into())]));
    assert!(shown(&ws).contains("Answer the question"));
    hear(&mut ws, Data::map([("state", "refused".into())]));
    assert!(shown(&ws).contains("not shared"));
    assert!(asked(&mut ws).is_empty());
    ws.send(CALENDAR, CALENDAR, "again".into());
    assert_eq!(asked(&mut ws)[0].get("again"), Some(&true.into()));
    // Turned off in Settings, only Settings turns it on.
    hear(&mut ws, Data::map([("state", "off".into())]));
    let view = shown(&ws);
    assert!(view.contains("Turn it on in Settings") && !view.contains("Allow…"));
}

#[test]
fn it_says_when_events_are_left_out() {
    let (_user, mut ws) = open();
    hear(&mut ws, week());
    assert!(!shown(&ws).contains("not shown"));
    let Data::Map(mut busy) = week() else {
        panic!("a week is a map");
    };
    busy.insert("more".to_owned(), 5.into());
    hear(&mut ws, Data::Map(busy));
    assert!(shown(&ws).contains("5 more events are not shown"));
}

#[test]
fn its_events_are_not_in_the_state_kept_on_disk() {
    let (_user, mut ws) = open();
    hear(&mut ws, week());
    let state = ws.slot(CALENDAR).unwrap().state().unwrap().unwrap();
    assert!(!format!("{state:?}").contains("Swimming"));
}
