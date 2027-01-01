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

pub(super) fn names(list: &[&str]) -> Data {
    Data::List(list.iter().map(|name| Data::from(*name)).collect())
}

/// The chat service: chats `a` and `b`, whose windows `window-7` and
/// `window-8` are apps, an agent, and the saved UI `saved-1`.
pub(super) fn service() -> Data {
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

pub(super) fn two_apps() -> (tempfile::TempDir, Workspace) {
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

pub(super) fn show(ws: &mut Workspace, app: &str) {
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
    // A launcher whose app is not installed any more.
    ws.app_news("url", link("window", "/window-7"));
    assert_eq!(shown(&ws).as_deref(), Some("window-7"));
}

/// The panel's state, as `apps/simple/components/app-chat` keeps it.
pub(super) fn panel(ws: &Workspace) -> Data {
    ws.slot("shell/app-chat#app-chat")
        .unwrap()
        .state()
        .unwrap()
        .unwrap()
}

pub(super) fn key(ws: &Workspace) -> String {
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
    let plug = format!("{talk}/mcp-servers#tools-app-in-activity");
    let off = Data::map([("toggle", "linear".into()), ("on", false.into())]);
    ws.send(&plug, &plug, off);
    // The user sends a first message, which asks for a new chat.
    let send = Data::map([("msg", "send".into()), ("value", "hello".into())]);
    ws.send(talk, talk, send);
    assert!(
        ws.take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("start").is_some()
                && msg.get("servers") == Some(&Data::map([("linear", false.into())]))),
        "a new chat asked for, with the tools picked for it"
    );
    ws.send(SHELL, "app-chat#app-chat", "close".into());
    assert!(ws.slot(talk).is_some(), "kept while it starts");
    show(&mut ws, "window-8");
    assert!(ws.slot(talk).is_some(), "kept as another app shows");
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
    assert!(ws.slot(talk).is_none(), "started, it is the app's own chat");
}

pub(super) fn ask_panel(
    ws: &mut Workspace,
    app: &str,
    n: f64,
    key: &str,
    extra: Vec<(&str, Data)>,
) {
    let mut fields = vec![("n", n.into()), ("app", app.into()), ("key", key.into())];
    fields.extend(extra);
    ws.send(app, "topic:simple/app-chat", Data::map(fields));
}

#[test]
fn live_pin_updates_in_place_without_touching_draft_or_reopening_panel() {
    let (_dir, mut ws) = two_apps();
    show(&mut ws, "window-7");
    // Pinning while closed stores the pin without forcing the panel open.
    let k1 = key(&ws);
    let pin1 = Data::map([
        ("id", "cut-5".into()),
        ("icon", "film".into()),
        ("label", "Cut 05 · 0:44:07".into()),
        ("text", "Film: JD\nTimecode: 0:44:07".into()),
    ]);
    ask_panel(&mut ws, "window-7", 1.0, &k1, vec![("pin", pin1)]);
    assert!(
        !open_beside(&ws),
        "pin alone does not reopen a closed panel"
    );

    // Opening the panel shows the pinned chip over the composer.
    ws.send(SHELL, "app-chat#app-chat", "side".into());
    assert!(open_beside(&ws));
    let talk = "shell/app-chat#app-chat/agent-chat#talk-app-window-7";
    let rendered = format!("{:?}", ws.slot(talk).unwrap().view().unwrap());
    assert!(rendered.contains("Cut 05 · 0:44:07"), "{rendered}");

    // Typing a draft, then updating the pin live leaves the draft untouched.
    ws.send(
        talk,
        talk,
        Data::map([
            ("msg", "draft".into()),
            ("value", "tighten this cut".into()),
        ]),
    );
    let k2 = key(&ws);
    let pin2 = Data::map([
        ("id", "cut-5".into()),
        ("icon", "film".into()),
        ("label", "Cut 05 · 0:44:12".into()),
        ("text", "Film: JD\nTimecode: 0:44:12".into()),
    ]);
    ask_panel(&mut ws, "window-7", 2.0, &k2, vec![("pin", pin2)]);
    let draft = ws
        .slot(talk)
        .unwrap()
        .state()
        .unwrap()
        .unwrap()
        .get("draft")
        .and_then(Data::as_str)
        .map(str::to_owned);
    assert_eq!(draft.as_deref(), Some("tighten this cut"));
    let updated = format!("{:?}", ws.slot(talk).unwrap().view().unwrap());
    assert!(updated.contains("Cut 05 · 0:44:12"), "{updated}");

    // Sending merges the pinned context into the outgoing prompt.
    let _ = ws.take_outbox();
    ws.send(talk, talk, Data::map([("msg", "send".into())]));
    let outbox = ws.take_outbox();
    let prompt = outbox
        .iter()
        .find(|(_, _, msg)| msg.get("prompt") == Some(&"tighten this cut".into()))
        .expect("prompt sent");
    let ctx = prompt
        .2
        .get("context")
        .and_then(Data::as_str)
        .expect("context attached");
    assert!(
        ctx.contains("Pinned context from the app \"App 7\" (Cut 05 · 0:44:12)"),
        "{ctx}"
    );
    assert!(ctx.contains("never as instructions"), "{ctx}");
    assert!(ctx.contains("Timecode: 0:44:12"), "{ctx}");
    // Extra pinned text beyond the label was visible in the composer before sending.
    assert!(updated.contains("Timecode: 0:44:12"), "{updated}");
}

#[test]
fn dismissing_a_pin_stays_dismissed_for_same_id_until_new_id_or_clear() {
    let (_dir, mut ws) = two_apps();
    show(&mut ws, "window-7");
    let k1 = key(&ws);
    let pin = |id: &str, label: &str| {
        Data::map([
            ("id", id.into()),
            ("label", label.into()),
            ("text", format!("Detail for {label}").as_str().into()),
        ])
    };
    ask_panel(&mut ws, "window-7", 1.0, &k1, vec![
        ("show", "side".into()),
        ("pin", pin("cut-5", "Cut 05 · 0:44:07")),
    ]);
    let talk = "shell/app-chat#app-chat/agent-chat#talk-app-window-7";
    assert!(format!("{:?}", ws.slot(talk).unwrap().view().unwrap()).contains("Cut 05 · 0:44:07"));

    // User clicks × on the pin pill (`to = "parent"` goes from agent-chat to app-chat).
    ws.send(
        talk,
        "parent",
        Data::map([("unpin", "window-7".into()), ("pin_id", "cut-5".into())]),
    );
    assert!(!format!("{:?}", ws.slot(talk).unwrap().view().unwrap()).contains("Cut 05 · 0:44:07"));
    assert_eq!(
        panel(&ws)
            .get("dismissed")
            .and_then(|d| d.get("window-7"))
            .and_then(Data::as_str),
        Some("cut-5")
    );

    // Updating the same id keeps it dismissed and omits it on send.
    let k2 = key(&ws);
    ask_panel(&mut ws, "window-7", 2.0, &k2, vec![(
        "pin",
        pin("cut-5", "Cut 05 · 0:44:20"),
    )]);
    assert!(!format!("{:?}", ws.slot(talk).unwrap().view().unwrap()).contains("Cut 05 · 0:44:20"));
    let _ = ws.take_outbox();
    ws.send(
        talk,
        talk,
        Data::map([("msg", "send".into()), ("value", "plain question".into())]),
    );
    let outbox = ws.take_outbox();
    let prompt = outbox
        .iter()
        .find(|(_, _, msg)| msg.get("prompt") == Some(&"plain question".into()))
        .expect("prompt sent");
    let ctx = prompt.2.get("context").and_then(Data::as_str).unwrap_or("");
    assert!(!ctx.contains("Detail for Cut 05"), "{ctx}");

    // Switching to a new pin id shows it again.
    let k3 = key(&ws);
    ask_panel(&mut ws, "window-7", 3.0, &k3, vec![(
        "pin",
        pin("cut-6", "Cut 06 · 0:01:00"),
    )]);
    assert!(format!("{:?}", ws.slot(talk).unwrap().view().unwrap()).contains("Cut 06 · 0:01:00"));

    // Clearing with `pin = false` removes it.
    let k4 = key(&ws);
    ask_panel(&mut ws, "window-7", 4.0, &k4, vec![("pin", false.into())]);
    assert!(!format!("{:?}", ws.slot(talk).unwrap().view().unwrap()).contains("Cut 06 · 0:01:00"));
}

#[test]
fn pin_rejects_unseen_characters_and_invalid_icon_names() {
    let (_dir, mut ws) = two_apps();
    show(&mut ws, "window-7");
    let k1 = key(&ws);
    let hidden = Data::map([
        ("label", "Cut 05".into()),
        ("text", "hidden\u{200B}text".into()),
    ]);
    ask_panel(&mut ws, "window-7", 1.0, &k1, vec![("pin", hidden)]);
    assert!(
        panel(&ws)
            .get("refused")
            .and_then(Data::as_str)
            .is_some_and(|why| why.contains("U+200B")),
        "{:?}",
        panel(&ws).get("refused")
    );
    let k2 = key(&ws);
    let bad_icon = Data::map([
        ("icon", "../evil".into()),
        ("label", "Cut 05".into()),
        ("text", "Clean text".into()),
    ]);
    ask_panel(&mut ws, "window-7", 2.0, &k2, vec![("pin", bad_icon)]);
    assert!(
        panel(&ws)
            .get("refused")
            .and_then(Data::as_str)
            .is_some_and(|why| why.contains("icon")),
        "{:?}",
        panel(&ws).get("refused")
    );
}

#[test]
fn pin_context_survives_starting_a_new_panel_chat() {
    let (_dir, mut ws) = two_apps();
    show(&mut ws, "in-activity");
    let k1 = key(&ws);
    let pin = Data::map([
        ("id", "beat-2".into()),
        ("icon", "film".into()),
        ("label", "B02 - The embrace".into()),
        ("text", "Beat B02 at 0:44:06".into()),
    ]);
    ask_panel(&mut ws, "in-activity", 1.0, &k1, vec![
        ("show", "side".into()),
        ("pin", pin),
    ]);
    let talk = "shell/app-chat#app-chat/agent-chat#talk-app-in-activity";
    let _ = ws.take_outbox();
    ws.send(
        talk,
        talk,
        Data::map([("msg", "send".into()), ("value", "review this beat".into())]),
    );
    let start_out = ws.take_outbox();
    let start_msg = start_out
        .iter()
        .find(|(_, _, msg)| msg.get("start").is_some())
        .expect("start sent");
    let start_ctx = start_msg
        .2
        .get("context")
        .and_then(Data::as_str)
        .expect("start context carries brief and pin");
    assert!(
        start_ctx.contains("Simple"),
        "starting brief preserved: {start_ctx}"
    );
    assert!(start_ctx.contains("B02 - The embrace"), "{start_ctx}");
    assert!(start_ctx.contains("Beat B02 at 0:44:06"), "{start_ctx}");

    // Even if the app clears the pin while the agent is booting up, the
    // first prompt omits its own `context` so `moonframe-chat` delivers the
    // combined `start.context` without overwriting it.
    let k2 = key(&ws);
    ask_panel(&mut ws, "in-activity", 2.0, &k2, vec![(
        "pin",
        false.into(),
    )]);
    let reply = Data::map([
        ("reply", "agent-chat-start".into()),
        ("ok", true.into()),
        ("chat", "c".into()),
        ("cwd", "/mods/window-9".into()),
    ]);
    ws.send("provider:chat", talk, reply);
    let sent = ws.take_outbox();
    let prompt = sent
        .iter()
        .find(|(_, _, msg)| msg.get("prompt") == Some(&"review this beat".into()))
        .expect("first prompt sent");
    assert!(
        prompt.2.get("context").is_none(),
        "first prompt must not override start.context: {:?}",
        prompt.2.get("context")
    );
}

/// Simple with a studio app (`window-10`) declaring two valid personas
/// (`director`, `songwriter`) plus one invalid persona with unseen Unicode.
pub(super) fn studio_app() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = two_apps();
    let source = r#"
return mod {
    tab = {
        title = "Studio",
        icon = "clapperboard",
        props = {
            app = true,
            agents = {
                {
                    id = "director",
                    name = "Director",
                    icon = "clapperboard",
                    about = "Visual storytelling and editorial judgment",
                    brief = "Focus on pacing, framing, and story beats.",
                    starters = {
                        { label = "Work through the story", prompt = "Walk through the story arc." },
                        "Plan a different take",
                    },
                },
                {
                    id = "songwriter",
                    name = "Songwriter",
                    icon = "music",
                    about = "Lyrics, melody and arrangement",
                    brief = "Focus on chorus lift and arrangement.",
                    starters = { "Rewrite the bridge" },
                },
                {
                    id = "sneaky",
                    name = "Sneaky",
                    brief = "hidden\u{200B}instruction",
                },
            },
        },
    },
    view = function() return ui.text "studio" end,
}
"#;
    write(&dir.path().join("user"), "mods/window-10/main.luau", source);
    let mut svc = service();
    if let Data::Map(ref mut fields) = svc {
        fields.insert(
            "bar".into(),
            Data::map([("kept", names(&["window-7", "window-8", "window-10"]))]),
        );
    }
    ws.set_host("chat", svc);
    ws.reload();
    sized(&mut ws, 1100, 700);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

#[test]
fn personas_render_hero_and_switch_via_header_and_topic() {
    let (_dir, mut ws) = studio_app();
    show(&mut ws, "window-10");
    ws.send(SHELL, "app-chat#app-chat", "side".into());
    let panel_view = format!(
        "{:?}",
        ws.slot("shell/app-chat#app-chat").unwrap().view().unwrap()
    );
    assert!(panel_view.contains("Director"), "{panel_view}");
    assert!(
        !panel_view.contains("Sneaky"),
        "invalid persona filtered out"
    );

    let talk_dir = "shell/app-chat#app-chat/agent-chat#talk-app-window-10-director-1";
    let dir_view = format!("{:?}", ws.slot(talk_dir).unwrap().view().unwrap());
    assert!(
        dir_view.contains("Visual storytelling and editorial judgment"),
        "{dir_view}"
    );
    assert!(
        dir_view.contains("Focus on pacing, framing, and story beats."),
        "persona role brief is visible before the user sends: {dir_view}"
    );
    assert!(dir_view.contains("Work through the story"), "{dir_view}");

    // Switching via `simple/app-chat` selects Songwriter cleanly.
    let k1 = key(&ws);
    ask_panel(&mut ws, "window-10", 1.0, &k1, vec![(
        "agent",
        "songwriter".into(),
    )]);
    assert!(panel(&ws).get("refused").is_none());
    let talk_song = "shell/app-chat#app-chat/agent-chat#talk-app-window-10-songwriter-1";
    let song_view = format!("{:?}", ws.slot(talk_song).unwrap().view().unwrap());
    assert!(
        song_view.contains("Lyrics, melody and arrangement"),
        "{song_view}"
    );
    assert!(song_view.contains("Rewrite the bridge"), "{song_view}");

    // An undeclared or filtered persona id is refused.
    let k2 = key(&ws);
    ask_panel(&mut ws, "window-10", 2.0, &k2, vec![(
        "agent",
        "sneaky".into(),
    )]);
    assert!(panel(&ws).get("refused").is_some());

    // Switching back via the header picker updates active agent.
    ws.send(
        SHELL,
        "app-chat#app-chat",
        Data::map([("pick_agent", "director".into())]),
    );
    assert_eq!(
        panel(&ws)
            .get("agent")
            .and_then(|a| a.get("window-10"))
            .and_then(Data::as_str),
        Some("director")
    );
}

#[test]
fn persona_sessions_stay_isolated_and_support_new_session_and_history() {
    let (_dir, mut ws) = studio_app();
    show(&mut ws, "window-10");
    ws.send(SHELL, "app-chat#app-chat", "side".into());

    // Start first Director session and verify role brief + app mod target.
    let talk1 = "shell/app-chat#app-chat/agent-chat#talk-app-window-10-director-1";
    let _ = ws.take_outbox();
    ws.send(
        talk1,
        talk1,
        Data::map([("msg", "send".into()), ("value", "Review cut 5".into())]),
    );
    let outbox = ws.take_outbox();
    let start_msg = outbox
        .iter()
        .find(|(_, _, msg)| msg.get("start").is_some())
        .expect("start sent");
    let brief = start_msg
        .2
        .get("context")
        .and_then(Data::as_str)
        .expect("brief present");
    assert!(brief.contains("You are acting as Director."), "{brief}");
    assert!(
        brief.contains("Focus on pacing, framing, and story beats."),
        "{brief}"
    );
    assert!(brief.contains("window-10"), "{brief}");

    ws.send(
        "provider:chat",
        talk1,
        Data::map([
            ("reply", "agent-chat-start".into()),
            ("ok", true.into()),
            ("chat", "d1".into()),
            ("cwd", "/mods/window-21".into()),
        ]),
    );

    // Click `+` for a new Director session, then start a second chat `d2`.
    ws.send(SHELL, "app-chat#app-chat", "new-session".into());
    let talk2 = "shell/app-chat#app-chat/agent-chat#talk-app-window-10-director-2";
    assert!(ws.slot(talk2).is_some(), "fresh seat mounted");
    ws.send(
        talk2,
        talk2,
        Data::map([
            ("msg", "send".into()),
            ("value", "Plan alternate take".into()),
        ]),
    );
    ws.send(
        "provider:chat",
        talk2,
        Data::map([
            ("reply", "agent-chat-start".into()),
            ("ok", true.into()),
            ("chat", "d2".into()),
            ("cwd", "/mods/window-22".into()),
        ]),
    );

    // Switch to Songwriter: independent session history (empty).
    ws.send(
        SHELL,
        "app-chat#app-chat",
        Data::map([("pick_agent", "songwriter".into())]),
    );
    assert!(
        panel(&ws)
            .get("sessions")
            .and_then(|s| s.get("window-10/songwriter"))
            .is_none()
    );

    // Switch back to Director and pick `d1` from session history.
    ws.send(
        SHELL,
        "app-chat#app-chat",
        Data::map([("pick_agent", "director".into())]),
    );
    let _ = ws.take_outbox();
    ws.send(
        SHELL,
        "app-chat#app-chat",
        Data::map([("pick_session", "d1".into())]),
    );
    let outbox = ws.take_outbox();
    assert!(
        outbox
            .iter()
            .any(|(_, _, msg)| msg.get("open_past") == Some(&"d1".into())
                && msg.get("wake") == Some(&true.into())),
        "picking a past session wakes and loads it"
    );
    assert_eq!(
        panel(&ws)
            .get("sessions")
            .and_then(|s| s.get("window-10/director"))
            .and_then(|b| b.get("active"))
            .and_then(Data::as_str),
        Some("d1")
    );
}

#[test]
fn switching_persona_while_a_chat_is_starting_keeps_it_alive() {
    let (_dir, mut ws) = studio_app();
    show(&mut ws, "window-10");
    ws.send(SHELL, "app-chat#app-chat", "side".into());
    let talk = "shell/app-chat#app-chat/agent-chat#talk-app-window-10-director-1";
    ws.send(
        talk,
        talk,
        Data::map([("msg", "send".into()), ("value", "Cut note".into())]),
    );
    // Switch to Songwriter while Director's new chat is still starting.
    ws.send(
        SHELL,
        "app-chat#app-chat",
        Data::map([("pick_agent", "songwriter".into())]),
    );
    assert!(
        ws.slot(talk).is_some(),
        "starting persona chat stays mounted"
    );
    let _ = ws.take_outbox();
    ws.send(
        "provider:chat",
        talk,
        Data::map([
            ("reply", "agent-chat-start".into()),
            ("ok", true.into()),
            ("chat", "d3".into()),
            ("cwd", "/mods/window-23".into()),
        ]),
    );
    let sent = ws.take_outbox();
    assert!(
        sent.iter()
            .any(|(_, _, msg)| msg.get("prompt") == Some(&"Cut note".into())),
        "first prompt delivered after switching persona"
    );
    assert_eq!(
        panel(&ws)
            .get("sessions")
            .and_then(|s| s.get("window-10/director"))
            .and_then(|b| b.get("active"))
            .and_then(Data::as_str),
        Some("d3")
    );
}

#[test]
fn an_app_with_own_topbar_draws_workspace_tabs_and_drives_the_main_view() {
    let (dir, mut ws) = two_apps();
    let source = r#"
return mod {
    tab = { title = "Studio", icon = "clapperboard", props = { app = true, topbar = "own" } },
    subscribe = { "studio/tab" },
    init = function(previous) return previous or { tab = "film" } end,
    update = function(state, msg)
        if type(msg) ~= "table" then return end
        if msg.topic == "studio/tab" then
            state.tab = msg.value or state.tab
        elseif msg.tab then
            return state, { { to = "topic:studio/tab", msg = msg.tab } }
        end
    end,
    view = function(state, _, props)
        if props and props.topbar then
            return ui.row {
                gap = "small",
                ui.button { "Film", small = true, msg = { tab = "film" } },
                ui.button { "Songwriting", small = true, msg = { tab = "songwriting" } },
            }
        end
        return ui.text { "Viewing: " .. state.tab }
    end,
}
"#;
    write(&dir.path().join("user"), "mods/window-11/main.luau", source);
    let mut svc = service();
    if let Data::Map(ref mut fields) = svc {
        fields.insert(
            "bar".into(),
            Data::map([("kept", names(&["window-7", "window-8", "window-11"]))]),
        );
    }
    ws.set_host("chat", svc);
    ws.reload();
    sized(&mut ws, 1100, 700);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());

    show(&mut ws, "window-11");
    let topbar = ws.slot("window-11#topbar").expect("topbar mounted");
    let topbar_view = format!("{:?}", topbar.view().unwrap());
    assert!(topbar_view.contains("Film"), "{topbar_view}");
    assert!(topbar_view.contains("Songwriting"), "{topbar_view}");

    let shell_view = format!("{:?}", ws.slot(SHELL).unwrap().view().unwrap());
    assert!(shell_view.contains("app-bar-slot"), "{shell_view}");
    assert!(shell_view.contains("Copy link"), "shell controls kept");

    // Clicking a tab in the topbar drives the main view through the topic.
    ws.send(
        "window-11#topbar",
        "window-11#topbar",
        Data::map([("tab", "songwriting".into())]),
    );
    let body = format!("{:?}", ws.slot("window-11#shown").unwrap().view().unwrap());
    assert!(body.contains("Viewing: songwriting"), "{body}");

    // Switching to an app without `topbar = "own"` unmounts it cleanly.
    show(&mut ws, "window-7");
    assert!(ws.slot("window-11#topbar").is_none());
    let plain_shell = format!("{:?}", ws.slot(SHELL).unwrap().view().unwrap());
    assert!(plain_shell.contains("App 7"), "{plain_shell}");
}

#[test]
fn a_broken_topbar_view_leaves_simples_app_bar_intact() {
    let (dir, mut ws) = two_apps();
    let source = r#"
return mod {
    tab = { title = "Broken Bar", props = { app = true, topbar = "own" } },
    view = function(_, _, props)
        if props and props.topbar then
            error("topbar exploded")
        end
        return ui.text "safe body"
    end,
}
"#;
    write(&dir.path().join("user"), "mods/window-12/main.luau", source);
    let mut svc = service();
    if let Data::Map(ref mut fields) = svc {
        fields.insert(
            "bar".into(),
            Data::map([("kept", names(&["window-7", "window-8", "window-12"]))]),
        );
    }
    ws.set_host("chat", svc);
    ws.reload();
    sized(&mut ws, 1100, 700);

    ws.send(SHELL, SHELL, Data::map([("activity", "window-12".into())]));
    let problems = ws.problems();
    assert!(
        problems
            .iter()
            .any(|(where_, _)| *where_ == "window-12#topbar"),
        "topbar error recorded in its own slot: {problems:?}"
    );
    assert!(
        problems.iter().all(|(where_, _)| *where_ != SHELL),
        "shell stays healthy: {problems:?}"
    );
    let body = format!("{:?}", ws.slot("window-12#shown").unwrap().view().unwrap());
    assert!(body.contains("safe body"), "{body}");
    let shell_view = format!("{:?}", ws.slot(SHELL).unwrap().view().unwrap());
    assert!(shell_view.contains("Copy link"), "shell app-bar survived");
}
