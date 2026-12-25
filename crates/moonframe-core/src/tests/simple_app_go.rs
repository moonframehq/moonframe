//! Simple's apps opening each other (`examples/simple/components/app-go`), a
//! `simple://` link to one (`simple-links`), and the key an app needs to ask
//! for its chat panel (`app-chat`).
use {
    super::{
        simple_plugins::{simple, sized},
        *,
    },
    crate::SHELL,
};

fn names(list: &[&str]) -> Data {
    Data::List(list.iter().map(|name| Data::from(*name)).collect())
}

/// Two chats, whose windows `window-7` and `window-8` are apps.
fn two_apps() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&[]);
    let chat = |id: &str, number: u32| {
        Data::map([
            ("id", id.into()),
            ("owner", SHELL.into()),
            ("cwd", format!("/mods/window-{number}").as_str().into()),
            ("status", "live".into()),
        ])
    };
    let service = Data::map([
        ("available", true.into()),
        ("chats", Data::List(vec![chat("a", 7), chat("b", 8)])),
        (
            "bar",
            Data::map([("kept", names(&["window-7", "window-8"]))]),
        ),
    ]);
    ws.set_host("chat", service);
    for number in [7, 8] {
        let source = format!(
            "return mod {{ tab = {{ title = 'App {number}', props = {{ app = true }} }},
                view = function() return ui.text 'app' end }}"
        );
        write(
            &dir.path().join("user"),
            &format!("mods/window-{number}/main.luau"),
            &source,
        );
    }
    ws.reload();
    sized(&mut ws, 1100, 700);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn shell(ws: &Workspace) -> Data {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.slot(SHELL).unwrap().state().unwrap().unwrap()
}

fn shown(ws: &Workspace) -> Option<String> {
    shell(ws)
        .get("app")
        .and_then(Data::as_str)
        .map(str::to_owned)
}

fn show(ws: &mut Workspace, app: &str) {
    ws.send(SHELL, SHELL, Data::map([("activity", app.into())]));
    assert_eq!(shown(ws).as_deref(), Some(app));
}

#[test]
fn a_window_opens_another_app_and_its_bar_leads_back() {
    let (_dir, mut ws) = two_apps();
    show(&mut ws, "window-7");
    let go = |target: Data| Data::map([("go", target)]);
    ws.send(SHELL, SHELL, go(Data::map([("app", "window-8".into())])));
    assert_eq!(shown(&ws).as_deref(), Some("window-8"));
    let from = shell(&ws).get("from").cloned().expect("a way back");
    assert_eq!(from.get("app").and_then(Data::as_str), Some("window-7"));
    ws.send(SHELL, SHELL, go(Data::map([("back", true.into())])));
    assert_eq!(shown(&ws).as_deref(), Some("window-7"));
    // An app that is not there opens nothing.
    ws.send(SHELL, SHELL, go(Data::map([("app", "window-9".into())])));
    assert_eq!(shown(&ws).as_deref(), Some("window-7"));
}

#[test]
fn a_simple_link_opens_an_app_and_nothing_else() {
    let (_dir, mut ws) = two_apps();
    let link = |host: &str, path: &str| {
        Data::map([
            ("url", format!("simple://{host}{path}").as_str().into()),
            ("scheme", "simple".into()),
            ("host", host.into()),
            ("path", path.into()),
        ])
    };
    ws.app_news("url", link("app", "/window-8"));
    assert_eq!(shown(&ws).as_deref(), Some("window-8"));
    for (host, path) in [
        ("settings", "/general"),
        ("app", "/../window-7"),
        ("app", "/window-7/more"),
    ] {
        ws.app_news("url", link(host, path));
        assert_eq!(shown(&ws).as_deref(), Some("window-8"), "{host}{path}");
    }
}

/// The panel's state, as `examples/simple/components/app-chat` keeps it.
fn panel(ws: &Workspace) -> Data {
    ws.slot("shell/app-chat#app-chat")
        .unwrap()
        .state()
        .unwrap()
        .unwrap()
}

fn key(ws: &Workspace) -> String {
    panel(ws)
        .get("key")
        .and_then(Data::as_str)
        .expect("a key")
        .to_owned()
}

fn ask(ws: &mut Workspace, n: f64, key: &str) {
    let value = Data::map([
        ("n", n.into()),
        ("app", "window-7".into()),
        ("key", key.into()),
        ("show", "side".into()),
    ]);
    ws.send("window-8", "topic:simple/app-chat", value);
}

fn open_beside(ws: &Workspace) -> bool {
    panel(ws)
        .get("open")
        .and_then(|open| open.get("window-7"))
        .and_then(Data::as_str)
        == Some("side")
}

#[test]
fn only_the_app_shown_with_its_key_opens_its_chat_panel() {
    let (_dir, mut ws) = two_apps();
    show(&mut ws, "window-7");
    // Another window that names the app shown, without its key.
    ask(&mut ws, 1.0, "guessed");
    assert!(!open_beside(&ws));
    assert!(panel(&ws).get("refused").is_some());
    let first = key(&ws);
    ask(&mut ws, 2.0, &first);
    assert!(open_beside(&ws));
    // Read off the topic, that key is spent.
    let second = key(&ws);
    assert_ne!(first, second);
    // Another app shown gets a key of its own.
    show(&mut ws, "window-8");
    assert_ne!(key(&ws), second);
}
