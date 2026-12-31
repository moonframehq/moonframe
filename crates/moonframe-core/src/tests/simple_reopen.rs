//! Simple's shell (`apps/simple`) opens as it was closed, and keeps the
//! chats marked as favorites at hand.
use {
    super::*,
    crate::{AppLayer, Request, Roots, SHELL, WindowState},
};

/// As it runs: without the starter's own mods.
fn roots(user: &Path) -> Roots {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(app),
        None,
        user.to_owned(),
    )
}

fn launch(memory: &Memory) -> Workspace {
    let roots = roots(Path::new("/nowhere"));
    let mut ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.take_outbox();
    ws.take_requests();
    ws
}

/// The chats `(id, window, favorite)` the provider has.
fn publish(ws: &mut Workspace, chats: &[(&str, i64, bool)]) {
    let chats = chats.iter().map(|(id, window, favorite)| {
        Data::map([
            ("id", (*id).into()),
            ("owner", SHELL.into()),
            ("cwd", format!("/mods/window-{window}").as_str().into()),
            ("status", "live".into()),
            ("favorite", (*favorite).into()),
            (
                "view",
                Data::map([("title", format!("Title of {id}").as_str().into())]),
            ),
        ])
    });
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("cwd", "/mods".into()),
        ("chats", Data::List(chats.collect())),
    ]);
    ws.set_host("chat", service);
    ws.take_outbox();
}

fn open(id: &str, window: i64) -> Data {
    let chat = Data::map([("chat", id.into()), ("window", Data::Integer(window))]);
    Data::map([("open", chat)])
}

fn state(ws: &Workspace, key: &str) -> Option<Data> {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    state.get(key).cloned()
}

/// The chat whose conversation shows.
fn shown(ws: &Workspace) -> Option<Data> {
    let tells = ws.agent_offers().remove(0).tells.unwrap();
    let Some(Data::List(chats)) = tells.get("chats") else {
        panic!("no chats");
    };
    let shown = |chat: &&Data| chat.get("shown") == Some(&true.into());
    chats
        .iter()
        .find(shown)
        .and_then(|chat| chat.get("id").cloned())
}

/// What the rows drawn in class `class` say, in order.
fn rows(ws: &Workspace, class: &str) -> Vec<String> {
    fn text(node: &Node) -> Option<String> {
        match node {
            Node::Text(text) => Some(text.text.to_string()),
            Node::Stack(stack) => stack.children.iter().find_map(text),
            _ => None,
        }
    }
    fn walk(node: &Node, class: &str, out: &mut Vec<String>) {
        if let Node::Split(split) = node {
            split
                .panes
                .iter()
                .flat_map(|pane| &pane.children)
                .for_each(|child| walk(child, class, out));
        }
        if let Node::Stack(stack) = node {
            if stack.look.class.iter().any(|name| name == class) {
                out.extend(text(node));
            }
            stack
                .children
                .iter()
                .for_each(|child| walk(child, class, out));
        }
    }
    let mut out = Vec::new();
    walk(ws.slot(SHELL).unwrap().view().unwrap(), class, &mut out);
    out
}

/// The windows of views asked for since the last call.
fn panes(ws: &mut Workspace) -> Vec<String> {
    let asked = ws.take_requests().into_iter();
    asked
        .filter_map(|(from, request)| match request {
            Request::Window(crate::WindowRequest::Pane(pane)) => Some(pane.instance.key(&from)),
            _ => None,
        })
        .collect()
}

#[test]
fn each_chats_windows_open_again_as_it_shows() {
    let user = tempfile::tempdir().unwrap();
    for n in [1, 2] {
        write(
            user.path(),
            &format!("mods/window-{n}/main.luau"),
            "return mod { tab = { title = 'Code' }, view = function() return ui.text 'code' end }",
        );
    }
    let memory = Memory::default();
    let chats = [("a", 1, false), ("b", 2, false)];
    let start = || {
        let roots = roots(user.path());
        let mut ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
        publish(&mut ws, &chats);
        ws
    };
    let mut ws = start();
    for (id, window) in [("a", 1), ("b", 2)] {
        ws.send(SHELL, SHELL, open(id, window));
        let out = [("place", "main".into()), ("at", "window".into())];
        ws.send(SHELL, SHELL, Data::map(out));
    }
    assert_eq!(panes(&mut ws), ["window-1#shown", "window-2#shown"]);
    ws.flush();
    drop(ws);
    let mut ws = start();
    assert_eq!(panes(&mut ws), ["window-2#shown"]);
    ws.send(SHELL, SHELL, open("a", 1));
    assert_eq!(panes(&mut ws), ["window-1#shown"]);
    // Once each; shown again, an open one comes forward.
    ws.send(SHELL, SHELL, open("b", 2));
    assert_eq!(panes(&mut ws), ["window-2#shown"]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn the_next_launch_shows_the_chat_the_last_one_did() {
    let memory = Memory::default();
    let mut ws = launch(&memory);
    let chats = [("a", 1, false), ("b", 2, false)];
    publish(&mut ws, &chats);
    ws.send(SHELL, SHELL, open("a", 1));
    ws.send(SHELL, SHELL, open("b", 2));
    ws.send(SHELL, SHELL, "alone".into());
    ws.flush();
    drop(ws);
    let mut ws = launch(&memory);
    publish(&mut ws, &chats);
    assert_eq!(shown(&ws), Some("2:b".into()));
    assert_eq!(state(&ws, "alone"), Some(true.into()));
    // Earlier Chats too, if that is what showed.
    ws.send(SHELL, SHELL, "history".into());
    ws.flush();
    drop(ws);
    let ws = launch(&memory);
    assert_eq!(state(&ws, "history"), Some(true.into()));
    assert_eq!(ws.chrome().remember, crate::Remember::First);
    // Closing its last window leaves it open.
    assert!(ws.chrome().stay_open);
}

/// Only the user's own click, or the app reopening, starts an agent again: a
/// package's sidebar and an agent can have a chat shown, no more.
#[test]
fn only_the_user_wakes_a_chat() {
    let memory = Memory::default();
    let mut ws = launch(&memory);
    publish(&mut ws, &[("a", 1, false), ("b", 2, false)]);
    // Either may be too old to be loaded, so it is asked for.
    let loaded = |ws: &mut Workspace, wake: bool| {
        let sent = ws.take_outbox().into_iter();
        sent.filter(|(_, _, msg)| msg.get("wake") == Some(&wake.into()))
            .filter_map(|(_, _, msg)| msg.get("open_past").cloned())
            .collect::<Vec<_>>()
    };
    let woken = |ws: &mut Workspace| loaded(ws, true);
    let value = Data::map([
        ("n", Data::Integer(1)),
        ("chat", "a".into()),
        ("window", Data::Integer(1)),
    ]);
    let asked = Data::map([("topic", "simple/open".into()), ("value", value)]);
    ws.send(SHELL, SHELL, asked);
    assert_eq!(shown(&ws), Some("1:a".into()));
    assert_eq!(loaded(&mut ws, false), [Data::from("a")]);
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("2:b"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    assert_eq!(shown(&ws), Some("2:b".into()));
    let sent = ws.take_outbox();
    let asks = |wake: bool| {
        let wants = move |msg: &Data| msg.get("wake") == Some(&wake.into());
        sent.iter().filter(|(_, _, msg)| wants(msg)).count()
    };
    assert_eq!((asks(false), asks(true)), (1, 0));
    ws.send(SHELL, SHELL, open("a", 1));
    assert_eq!(woken(&mut ws), [Data::from("a")]);
    ws.flush();
    drop(ws);
    let roots = roots(Path::new("/nowhere"));
    let mut ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
    assert_eq!(woken(&mut ws), [Data::from("a")]);
    // Behind Earlier Chats it waits until the user goes back to it.
    ws.send(SHELL, SHELL, "history".into());
    ws.flush();
    drop(ws);
    let roots = self::roots(Path::new("/nowhere"));
    let mut ws = Workspace::open_with(roots, false, Some(Box::new(memory)));
    assert!(woken(&mut ws).is_empty());
    ws.send(SHELL, SHELL, "history".into());
    assert_eq!(woken(&mut ws), [Data::from("a")]);
}

#[test]
fn a_prompt_being_written_is_there_at_the_next_launch() {
    let memory = Memory::default();
    let talk = "shell/agent-chat#talk-1";
    let mut ws = launch(&memory);
    publish(&mut ws, &[]);
    let draft = |text: &str| Data::map([("msg", "draft".into()), ("value", text.into())]);
    ws.send(talk, talk, draft("a road trip"));
    ws.flush();
    drop(ws);
    let kept = |ws: &Workspace, key: &str| {
        let state = ws.slot(talk).unwrap().state().unwrap().unwrap();
        state.get(key).cloned()
    };
    let mut ws = launch(&memory);
    publish(&mut ws, &[]);
    assert_eq!(kept(&ws, "draft"), Some("a road trip".into()));
    // Sent as the app quits, before the chat started: nothing waits forever.
    ws.send(talk, talk, "send-draft".into());
    assert_eq!(kept(&ws, "draft"), Some("".into()));
    ws.flush();
    drop(ws);
    let ws = launch(&memory);
    assert_eq!(kept(&ws, "draft"), Some("a road trip".into()));
    assert_eq!(kept(&ws, "waiting"), None);
}

#[test]
fn favorites_are_a_click_away_over_a_new_chat() {
    let mut ws = launch(&Memory::default());
    let history = Data::map([
        ("revision", Data::Integer(1)),
        ("total", Data::Integer(9)),
        ("unread", Data::Integer(0)),
        ("folders", Data::List(vec![])),
    ]);
    let service = Data::map([
        ("available", true.into()),
        ("cwd", "/mods".into()),
        ("chats", Data::List(vec![])),
        ("history", history),
    ]);
    ws.set_host("chat", service);
    // Asked for, as they may be too old to be loaded.
    let sent = ws.take_outbox();
    let asked =
        |(_, _, msg): &&(String, String, Data)| msg.get("history") == Some(&"favorites".into());
    let (_, _, page) = sent.iter().find(asked).unwrap();
    let row = Data::map([
        ("chat", "c".into()),
        ("cwd", "/mods/window-3".into()),
        ("title", "Title of c".into()),
        ("favorite", true.into()),
    ]);
    let answer = Data::map([
        ("reply", page.get("id").unwrap().clone()),
        ("ok", true.into()),
        ("rows", Data::List(vec![row.clone()])),
    ]);
    ws.send("provider:chat", SHELL, answer);
    assert_eq!(rows(&ws, "favorite"), ["Title of c"]);
    ws.send(SHELL, SHELL, Data::map([("open", row)]));
    assert_eq!(shown(&ws), Some("3:c".into()));
    assert!(rows(&ws, "favorite").is_empty());
    let mark = Data::map([("favorite", "c".into()), ("on", true.into())]);
    ws.take_outbox();
    // The star under the title, and an agent, mark one the same way.
    let title = "shell/ui-bookmark#versions-1";
    ws.send(title, title, "star".into());
    let (to, msg) = ws
        .agent_command(SHELL, "add_favorite", Some("3:c"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    let sent = ws.take_outbox();
    let marks = sent.iter().filter(|(_, _, msg)| *msg == mark);
    assert_eq!(marks.count(), 2, "{sent:?}");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_favorite_refused_says_why_until_the_next_click() {
    let mut ws = launch(&Memory::default());
    publish(&mut ws, &[("a", 1, false)]);
    let answer = |ok: bool| {
        Data::map([
            ("action", "favorite".into()),
            ("ok", ok.into()),
            ("error", "too many".into()),
        ])
    };
    ws.send("provider:chat", SHELL, answer(false));
    assert_eq!(rows(&ws, "simple-refused"), ["too many"]);
    ws.send(SHELL, SHELL, "history".into());
    assert!(rows(&ws, "simple-refused").is_empty());
    ws.send("provider:chat", SHELL, answer(true));
    assert!(rows(&ws, "simple-refused").is_empty());
}

#[test]
fn a_chat_opened_from_the_launcher_gets_room_for_its_window_again() {
    let memory = Memory::default();
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "mods/window-1/main.luau",
        r#"return mod { tab = { title = "Map", icon = "map", props = {} }, view = function() return ui.text "map" end }"#,
    );
    let roots = roots(user.path());
    let mut ws = Workspace::open_with(roots, false, Some(Box::new(memory)));
    ws.set_window(WindowState {
        size: Some((680, 136)),
        ..WindowState::default()
    });
    publish(&mut ws, &[("a", 1, true)]);
    let grown = |ws: &mut Workspace| {
        let asked = ws.take_requests().into_iter();
        asked
            .filter_map(|(_, asked)| match asked {
                Request::Grow(crate::Room::AtLeast { width, .. }) => Some(width),
                _ => None,
            })
            .fold(0.0, f32::max)
    };
    grown(&mut ws);
    // By a click, by a package's sidebar, and by an agent.
    let topic = |n: i64| {
        let ask = Data::map([
            ("n", Data::Integer(n)),
            ("chat", "a".into()),
            ("window", Data::Integer(1)),
        ]);
        Data::map([("topic", "simple/open".into()), ("value", ask)])
    };
    let (_, shown) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    let size = |ws: &mut Workspace, width: u32| {
        ws.set_window(WindowState {
            size: Some((width, 480)),
            ..WindowState::default()
        });
    };
    for (width, msg, asked) in [
        (680, open("a", 1), 1228.0),
        // Shown again in a window large enough, it leaves the size alone.
        (900, open("a", 1), 728.0),
        (680, topic(1), 1228.0),
        (900, topic(2), 728.0),
        (680, shown.clone(), 1228.0),
        (900, shown, 728.0),
        (680, open("a", 1), 1228.0),
    ] {
        ws.send(SHELL, SHELL, "new".into());
        size(&mut ws, width);
        ws.send(SHELL, SHELL, msg);
        assert_eq!(grown(&mut ws), asked, "{width}");
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
