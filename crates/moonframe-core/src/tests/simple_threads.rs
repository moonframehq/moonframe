//! The `examples/simple-threads` package in Simple: its sidebar groups the
//! chats, and shows one through the topic Simple's guarded shell hears.
use {
    super::*,
    crate::{AppLayer, ListWindow, Request, Roots, SHELL, WindowState},
};

const THREADS: &str = "threads";

fn simple(package: bool, user: &Path) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut packages = vec![root.join("examples/projects")];
    if package {
        packages.push(root.join("examples/simple-threads"));
    }
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    // As it runs: without the starter's own mods.
    let roots = Roots::profile(root.join("app"), packages, Some(app), None, user.to_owned());
    let mut ws = Workspace::open(roots, false);
    ws.take_outbox();
    ws
}

/// A chat of the shell's, `doing` what its agent's view says.
fn chat(id: &str, window: u32, doing: &str, asks: bool) -> Data {
    saying("e1", id, window, doing, asks)
}

/// The same, with the newest entry of its transcript.
fn saying(newest: &str, id: &str, window: u32, doing: &str, asks: bool) -> Data {
    let pull = Data::map([
        ("url", "https://github.com/o/r/pull/7".into()),
        ("repo", "o/r".into()),
        ("number", Data::Integer(7)),
        ("state", "Merged".into()),
    ]);
    let view = Data::map([
        ("status", doing.into()),
        ("title", format!("Title of {id}").as_str().into()),
        ("newest", newest.into()),
        ("pull_requests", Data::List(vec![pull])),
    ]);
    Data::map([
        ("id", id.into()),
        ("owner", SHELL.into()),
        ("cwd", format!("/mods/window-{window}").as_str().into()),
        ("status", "live".into()),
        ("waiting", asks.into()),
        ("view", view),
    ])
}

fn publish(ws: &mut Workspace, chats: Vec<Data>) {
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("cwd", "/mods".into()),
        ("chats", Data::List(chats)),
    ]);
    ws.set_host("chat", service);
    ws.take_outbox();
}

/// The words the sidebar draws, in order.
fn words(ws: &Workspace) -> Vec<String> {
    fn walk(node: &Node, out: &mut Vec<String>) {
        match node {
            Node::Text(text) => out.push(text.text.to_string()),
            Node::Stack(stack) => stack.children.iter().for_each(|child| walk(child, out)),
            Node::List(list) => list.rows.iter().for_each(|row| walk(row, out)),
            _ => {},
        }
    }
    let mut out = Vec::new();
    walk(ws.slot(THREADS).unwrap().view().unwrap(), &mut out);
    out
}

/// The keys the list finds its place by, one a row.
fn keys(ws: &Workspace) -> Vec<String> {
    let list = ws.list(THREADS, "threads").unwrap();
    list.rows
        .iter()
        .map(|row| match row {
            Node::Stack(stack) => stack.key.as_ref().unwrap().to_string(),
            other => panic!("not a row: {other:?}"),
        })
        .collect()
}

fn click(ws: &mut Workspace, msg: Data) {
    ws.send(THREADS, THREADS, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn field(ws: &Workspace, key: &str) -> Option<Data> {
    ws.slot(SHELL)
        .unwrap()
        .state()
        .unwrap()
        .unwrap()
        .get(key)
        .cloned()
}

fn open(id: &str, window: i64) -> Data {
    Data::map([("open", id.into()), ("window", Data::Integer(window))])
}

#[test]
fn simple_has_no_sidebar_until_the_package_adds_one() {
    for package in [false, true] {
        let user = tempfile::tempdir().unwrap();
        let ws = simple(package, user.path());
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        assert_eq!(ws.slot(THREADS).is_some(), package);
        assert_eq!(sidebar_shows(&ws), package);
    }
}

/// Whether the shell shows its sidebar's pane.
fn sidebar_shows(ws: &Workspace) -> bool {
    fn find(node: &Node) -> Option<bool> {
        match node {
            Node::Split(split) if split.id.as_deref() == Some("sidebar") => {
                Some(split.panes[0].visible)
            },
            Node::Split(split) => (split.panes.iter())
                .flat_map(|pane| &pane.children)
                .find_map(find),
            Node::Stack(stack) => stack.children.iter().find_map(find),
            _ => None,
        }
    }
    find(ws.slot(SHELL).unwrap().view().unwrap()).expect("no sidebar")
}

#[test]
fn a_launcher_has_no_sidebar_until_asked() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(true, user.path());
    let sized = |size| WindowState {
        size: Some(size),
        ..WindowState::default()
    };
    ws.set_window(sized((680, 136)));
    assert!(!sidebar_shows(&ws));
    // What it asked as it opened.
    ws.take_requests();
    // Its button asks for the room to show it.
    ws.send(SHELL, SHELL, Data::map([("sidebar", true.into())]));
    let asked = ws.take_requests();
    assert!(
        matches!(asked[..], [(
            _,
            Request::Grow(crate::Room::AtLeast {
                width: 968.0,
                height: 480.0
            })
        )]),
        "{asked:?}"
    );
    ws.set_window(sized((968, 480)));
    assert!(sidebar_shows(&ws));
    ws.send(SHELL, SHELL, Data::map([("sidebar", false.into())]));
    assert!(!sidebar_shows(&ws));
}

#[test]
fn chats_are_grouped_and_a_settled_one_comes_back_when_it_works() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(true, user.path());
    publish(&mut ws, vec![
        chat("a", 1, "idle", false),
        chat("b", 2, "working", false),
        chat("c", 3, "working", true),
    ]);
    let shown = words(&ws);
    let at = |word: &str| shown.iter().position(|shown| shown == word);
    assert!(
        at("Inbox") < at("Title of a") && at("Title of a") < at("Working"),
        "{shown:?}"
    );
    // One that asks waits for the user, though its turn still runs.
    assert!(at("Title of c") < at("Working"), "{shown:?}");
    assert!(at("Working") < at("Title of b"), "{shown:?}");
    assert!(
        at("Asks you").is_some() && at("Settled").is_none(),
        "{shown:?}"
    );

    let settle = Data::map([
        ("settle", "a".into()),
        ("newest", "e1".into()),
        ("title", "Title of a".into()),
    ]);
    click(&mut ws, settle);
    click(&mut ws, Data::map([("fold", "settled".into())]));
    let shown = words(&ws);
    let at = |word: &str| shown.iter().position(|shown| shown == word);
    assert!(
        at("Settled").is_some() && at("Settled") < at("Title of a"),
        "{shown:?}"
    );

    // Its program ended, so it has no view: still settled, by its name.
    let ended = Data::map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-1".into()),
        ("status", "ended".into()),
    ]);
    publish(&mut ws, vec![ended]);
    let shown = words(&ws);
    assert!(shown.contains(&"Settled".to_owned()), "{shown:?}");
    assert!(shown.contains(&"Title of a".to_owned()), "{shown:?}");

    // At work it is in play again, and stays so though it ends in the same
    // words as when it was settled.
    publish(&mut ws, vec![chat("a", 1, "working", false)]);
    assert!(!words(&ws).contains(&"Settled".to_owned()));
    publish(&mut ws, vec![saying("e3", "a", 1, "idle", false)]);
    let shown = words(&ws);
    assert!(
        shown.contains(&"Inbox".to_owned()) && !shown.contains(&"Settled".to_owned()),
        "{shown:?}"
    );
}

#[test]
fn a_row_keeps_its_key_as_its_chat_changes_group() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(true, user.path());
    let both = |doing| vec![chat("a", 1, doing, false), chat("b", 2, "working", false)];
    publish(&mut ws, both("idle"));
    assert_eq!(keys(&ws), [
        "group-inbox",
        "thread-a",
        "group-working",
        "thread-b"
    ]);
    publish(&mut ws, both("working"));
    assert_eq!(keys(&ws), ["group-working", "thread-a", "thread-b"]);
}

#[test]
fn a_row_shows_its_chat_and_a_sidebar_may_ask_for_a_new_one() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(true, user.path());
    publish(&mut ws, vec![
        chat("a", 1, "idle", false),
        chat("b", 2, "idle", false),
    ]);
    click(&mut ws, open("b", 2));
    assert_eq!(field(&ws, "current"), Some(Data::Integer(1)));
    click(&mut ws, open("a", 1));
    assert_eq!(field(&ws, "current"), Some(Data::Integer(2)));
    // Another sidebar may have a button for a new chat.
    let new = Data::map([("n", Data::Integer(9)), ("new", true.into())]);
    let heard = Data::map([("topic", "simple/open".into()), ("value", new)]);
    ws.send("topic:simple/open", SHELL, heard);
    assert_eq!(field(&ws, "current"), None);
    // Back to one already listed: not listed twice.
    click(&mut ws, open("b", 2));
    assert_eq!(field(&ws, "current"), Some(Data::Integer(1)));
    assert!(matches!(field(&ws, "chats"), Some(Data::List(chats)) if chats.len() == 2));
}

#[test]
fn an_ask_heard_again_does_not_move_the_user() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(true, user.path());
    publish(&mut ws, vec![chat("a", 1, "idle", false)]);
    click(&mut ws, open("a", 1));
    let last = ws.topic("simple/open").unwrap().clone();
    // The shell's own New Chat, then the topic's last value once more, as a
    // reload delivers it.
    ws.send(SHELL, SHELL, "new".into());
    let again = Data::map([("topic", "simple/open".into()), ("value", last)]);
    ws.send("topic:simple/open", SHELL, again);
    assert_eq!(field(&ws, "current"), None);
}

#[test]
fn a_sidebar_can_only_ask_to_show() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(true, user.path());
    publish(&mut ws, vec![chat("a", 1, "idle", false)]);
    for (key, value) in [
        ("forget", "a"),
        ("start", "claude"),
        ("prompt", "hi"),
        ("close", "a"),
    ] {
        let ask = Data::map([("n", Data::Integer(9)), (key, value.into())]);
        let heard = Data::map([("topic", "simple/open".into()), ("value", ask)]);
        ws.send("topic:simple/open", SHELL, heard);
        assert!(ws.take_outbox().is_empty(), "{key}");
    }
}

/// `chat` with `key` set to `value`, as the provider tells more of it.
fn with(chat: Data, key: &str, value: Data) -> Data {
    let Data::Map(mut fields) = chat else {
        panic!("not a chat: {chat:?}");
    };
    fields.insert(key.to_owned(), value);
    Data::Map(fields)
}

/// What the sidebar asked the app's clock.
fn timers(ws: &mut Workspace) -> Vec<Data> {
    (ws.take_outbox().into_iter())
        .filter(|(provider, ..)| provider == "clock")
        .map(|(_, _, msg)| msg)
        .collect()
}

#[test]
fn a_row_says_what_its_chat_waits_on_and_the_inbox_puts_that_first() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(true, user.path());
    publish(&mut ws, vec![
        chat("read", 1, "idle", false),
        with(chat("done", 2, "idle", false), "unread", true.into()),
        with(chat("asks", 3, "idle", true), "asks", "permission".into()),
        with(chat("picks", 4, "idle", true), "asks", "question".into()),
    ]);
    assert_eq!(keys(&ws), [
        "group-inbox",
        "thread-asks",
        "thread-picks",
        "thread-done",
        "thread-read",
    ]);
    let shown = words(&ws);
    assert!(
        shown.contains(&"Permission".to_owned()) && shown.contains(&"Question".to_owned()),
        "{shown:?}"
    );
}

#[test]
fn a_snoozed_chat_waits_for_its_time_unless_it_asks() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(true, user.path());
    let idle = || chat("a", 1, "idle", false);
    publish(&mut ws, vec![idle()]);
    click(&mut ws, Data::map([("menu", "a".into())]));
    click(&mut ws, Data::map([("snooze_for", "4h".into())]));
    assert_eq!(timers(&mut ws), [Data::map([
        ("start", "snooze-a".into()),
        ("seconds", Data::Integer(4 * 3600)),
    ])]);
    assert_eq!(keys(&ws), ["group-snoozed", "thread-a"]);
    let told = |left: i64| {
        Data::map([
            ("clock", "snooze-a".into()),
            ("left", Data::Integer(left)),
            ("ends", Data::Integer(1_800_000_000)),
        ])
    };
    ws.send("provider:clock", THREADS, told(3 * 3600));
    assert!(words(&ws).contains(&"3h".to_owned()), "{:?}", words(&ws));
    // A finished turn leaves it snoozed; a question brings it back, and once
    // answered it is put away again until its time.
    publish(&mut ws, vec![saying("e2", "a", 1, "idle", false)]);
    assert_eq!(keys(&ws), ["group-snoozed", "thread-a"]);
    publish(&mut ws, vec![chat("a", 1, "idle", true)]);
    assert_eq!(keys(&ws), ["group-inbox", "thread-a"]);
    publish(&mut ws, vec![idle()]);
    assert_eq!(keys(&ws), ["group-snoozed", "thread-a"]);
    // Its time came.
    let done = Data::map([("clock", "snooze-a".into()), ("done", true.into())]);
    ws.send("provider:clock", THREADS, done);
    assert_eq!(keys(&ws), ["group-inbox", "thread-a"]);
    // Woken by hand, the clock is told to stop.
    click(&mut ws, Data::map([("menu", "a".into())]));
    click(&mut ws, Data::map([("snooze_for", "1h".into())]));
    timers(&mut ws);
    click(&mut ws, Data::map([("wake", "a".into())]));
    assert_eq!(timers(&mut ws), [Data::map([("stop", "snooze-a".into())])]);
    assert_eq!(keys(&ws), ["group-inbox", "thread-a"]);
}

#[test]
fn snooze_is_offered_while_the_clock_has_a_timer_for_it() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(true, user.path());
    let chats = (0..18)
        .map(|n| chat(&format!("c{n}"), n + 1, "idle", false))
        .collect();
    publish(&mut ws, chats);
    for n in 0..17 {
        click(
            &mut ws,
            Data::map([("menu", format!("c{n}").as_str().into())]),
        );
        click(&mut ws, Data::map([("snooze_for", "1h".into())]));
    }
    // The clock runs 16 for a mod: the 17th was not asked for.
    assert_eq!(timers(&mut ws).len(), 16);
    let snoozed = keys(&ws)
        .iter()
        .filter(|key| key.starts_with("thread-"))
        .count();
    assert_eq!(snoozed, 18);
    assert!(!format!("{:?}", ws.slot(THREADS).unwrap().view()).contains("\"Snooze\""));
}

/// What the sidebar adds each time a chat streams, with as many chats as
/// Simple keeps. Run by hand:
/// `cargo test --release -p moonframe-core sidebar_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn sidebar_cost() {
    const ROUNDS: usize = 300;
    for count in [10, 100] {
        for package in [false, true] {
            let user = tempfile::tempdir().unwrap();
            let mut ws = simple(package, user.path());
            // What a window as high as Simple's shows of the list.
            ws.set_list_window(THREADS, "threads", ListWindow { start: 0, len: 20 });
            let mut took = Vec::new();
            for round in 0..ROUNDS + 50 {
                let chats = (0..count)
                    .map(|n| {
                        let doing = if n == 0 && round % 2 == 0 {
                            "working"
                        } else {
                            "idle"
                        };
                        chat(&format!("c{n}"), n + 1, doing, false)
                    })
                    .collect();
                let started = std::time::Instant::now();
                publish(&mut ws, chats);
                if round >= 50 {
                    took.push(started.elapsed());
                }
            }
            took.sort();
            println!(
                "{count} chats, sidebar {package}: p50 {:?}, p95 {:?}",
                took[ROUNDS / 2],
                took[ROUNDS * 95 / 100]
            );
        }
    }
}
