//! Simple's apps opening each other (`apps/simple/components/app-go`), a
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

/// The chat service: chats `a` and `b`, whose windows `window-7` and
/// `window-8` are apps, an agent, and the saved UI `saved-1`.
fn service() -> Data {
    let chat = |id: &str, number: u32| {
        Data::map([
            ("id", id.into()),
            ("owner", SHELL.into()),
            ("cwd", format!("/mods/window-{number}").as_str().into()),
            ("status", "live".into()),
        ])
    };
    let saved = Data::map([("id", "saved-1".into()), ("name", "Deal Desk".into())]);
    Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("agents", Data::List(vec!["claude".into()])),
        ("chats", Data::List(vec![chat("a", 7), chat("b", 8)])),
        ("saved", Data::List(vec![saved])),
        (
            "bar",
            Data::map([("kept", names(&["window-7", "window-8"]))]),
        ),
    ])
}

/// Simple with the apps' and the saved UI's mods, a plugin's app
/// (`in-activity`, no chat's window), and the chat service when `known`.
fn simple_with_apps(known: bool) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&["activity"]);
    if known {
        ws.set_host("chat", service());
    }
    for number in [7, 8] {
        let source = format!(
            "return mod {{ tab = {{ title = 'App {number}', props = {{ app = true }} }},
                view = function(_, _, props)
                    return ui.text (if props and props.alone then 'app alone' else 'app') end }}"
        );
        write(
            &dir.path().join("user"),
            &format!("mods/window-{number}/main.luau"),
            &source,
        );
    }
    let saved = "return mod { view = function() return ui.text 'desk' end }";
    write(&dir.path().join("user"), "mods/saved-1/main.luau", saved);
    ws.reload();
    sized(&mut ws, 1100, 700);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn two_apps() -> (tempfile::TempDir, Workspace) {
    simple_with_apps(true)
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

/// The panel's state, as `apps/simple/components/app-chat` keeps it.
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

#[test]
fn an_app_is_told_whether_a_chat_is_beside_it() {
    let (_dir, mut ws) = two_apps();
    show(&mut ws, "window-7");
    let alone = |ws: &Workspace| {
        let shown = ws.slot("window-7#shown").unwrap();
        format!("{:?}", shown.view().unwrap()).contains("app alone")
    };
    assert!(alone(&ws));
    let key = key(&ws);
    ask(&mut ws, 1.0, &key);
    assert!(open_beside(&ws));
    assert!(!alone(&ws));
}

/// Whether the new chat's composer starts an agent ahead (`chat-warm`).
fn warming(ws: &Workspace) -> bool {
    let talk = (1..10)
        .filter_map(|n| ws.slot(&format!("shell/agent-chat#talk-{n}")))
        .next()
        .expect("the new chat");
    format!("{:?}", talk.view().unwrap()).contains("chat-warm")
}

#[test]
fn a_saved_ui_a_window_or_link_opens_starts_no_agent() {
    let (_dir, mut ws) = two_apps();
    let go = Data::map([("go", Data::map([("saved", "saved-1".into())]))]);
    ws.send(SHELL, SHELL, go);
    assert_eq!(
        shell(&ws).get("opened").and_then(Data::as_str),
        Some("saved-1")
    );
    assert!(!warming(&ws), "nothing the user did");
    // Opened by the user's click, its new chat starts ahead as any does.
    let (_dir, mut ws) = two_apps();
    ws.send(SHELL, SHELL, Data::map([("open_ui", "saved-1".into())]));
    assert!(warming(&ws));
}

#[test]
fn a_link_that_comes_before_the_chats_waits_for_them() {
    let (_dir, mut ws) = simple_with_apps(false);
    let link = Data::map([
        ("url", "simple://app/window-8".into()),
        ("scheme", "simple".into()),
        ("host", "app".into()),
        ("path", "/window-8".into()),
    ]);
    ws.app_news("url", link);
    assert_eq!(shown(&ws), None);
    ws.set_host("chat", service());
    assert_eq!(shown(&ws).as_deref(), Some("window-8"));
}

#[test]
fn a_window_s_ask_before_the_chats_waits_for_them() {
    let (_dir, mut ws) = simple_with_apps(false);
    // The shell clears the topic after it, and hears that too.
    let ask = Data::map([("app", "window-8".into())]);
    ws.send("window-7", "topic:simple/go", ask);
    assert_eq!(shown(&ws), None);
    ws.set_host("chat", service());
    assert_eq!(shown(&ws).as_deref(), Some("window-8"));
}

#[test]
fn a_newer_ask_takes_the_place_of_one_still_waiting() {
    let (_dir, mut ws) = simple_with_apps(false);
    let go = |app: &str| Data::map([("go", Data::map([("app", app.into())]))]);
    // A chat's window, not known yet, then a plugin's app, there already.
    ws.send(SHELL, SHELL, go("window-8"));
    ws.send(SHELL, SHELL, go("in-activity"));
    assert_eq!(shown(&ws).as_deref(), Some("in-activity"));
    ws.set_host("chat", service());
    assert_eq!(
        shown(&ws).as_deref(),
        Some("in-activity"),
        "the newer one stays"
    );
}

#[test]
fn a_panel_chat_still_starting_stays_when_the_panel_closes() {
    let (_dir, mut ws) = two_apps();
    // A plugin's app is no chat's window: its panel starts one.
    show(&mut ws, "in-activity");
    let talk = "shell/app-chat#app-chat/agent-chat#talk-app-in-activity";
    ws.send(SHELL, "app-chat#app-chat", "side".into());
    assert!(ws.slot(talk).is_some(), "the panel's chat");
    // Untouched, it goes with the panel.
    ws.send(SHELL, "app-chat#app-chat", "close".into());
    assert!(ws.slot(talk).is_none(), "nothing was sent");
    ws.send(SHELL, "app-chat#app-chat", "side".into());
    // The user sends a first message, which asks for a new chat.
    let send = Data::map([("msg", "send".into()), ("value", "hello".into())]);
    ws.send(talk, talk, send);
    assert!(
        ws.take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("start").is_some()),
        "a new chat asked for"
    );
    ws.send(SHELL, "app-chat#app-chat", "close".into());
    assert!(ws.slot(talk).is_some(), "kept while it starts");
    show(&mut ws, "window-8");
    assert!(ws.slot(talk).is_some(), "kept as another app shows");
    let plug = format!("{talk}/mcp-servers#tools-app-in-activity");
    let off = Data::map([("toggle", "linear".into()), ("on", false.into())]);
    ws.send(&plug, &plug, off);
    // The provider answers the instance still drawn, which sends the prompt.
    let reply = Data::map([
        ("reply", "agent-chat-start".into()),
        ("ok", true.into()),
        ("chat", "c".into()),
        ("cwd", "/mods/window-9".into()),
    ]);
    ws.send("provider:chat", talk, reply);
    let sent = ws.take_outbox();
    assert!(
        sent.iter()
            .any(|(_, _, msg)| msg.get("prompt") == Some(&"hello".into())),
        "the first message reaches the agent"
    );
    // The tools picked for it are its own, after the last chat's are gone.
    let mcp: Vec<_> = sent.iter().filter(|(to, ..)| to == "mcp").collect();
    assert_eq!(mcp.len(), 2, "{mcp:?}");
    assert_eq!(mcp[0].2.get("forget"), Some(&"window-9".into()));
    assert_eq!(mcp[1].2.get("switch"), Some(&"linear".into()));
    assert_eq!(mcp[1].2.get("chat"), Some(&"window-9".into()));
    assert!(ws.slot(talk).is_none(), "started, it is the app's own chat");
}
