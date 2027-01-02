//! Copies of chats in Simple: one to send holds what its window keeps, and
//! one someone sent is opened after the user said so, to read, with its
//! window beside it.

use {
    super::*,
    crate::{AppLayer, Request, Roots, SHELL, entries::Entries},
};

mod notes;

const SHARE: &str = "shell/chat-share#share-1";
const LIST: &str = "shell/chat-history#list";
const OPEN: &str = "shell/open-copy#open";

fn map<const N: usize>(fields: [(&'static str, Data); N]) -> Data {
    Data::map(fields)
}

/// Simple, its chats and copies as the provider shares them, and the windows
/// of `received` as someone sent them.
fn simple(entries: &Entries) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "mods/window-1/main.luau",
        r#"return mod {
          init = function(previous) return previous or { ticked = 0 } end,
          update = function(state) state.ticked += 1 end,
          view = function(state) return ui.text(`ticked {state.ticked}`) end,
        }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        [
            root.join("examples/projects"),
            root.join("examples/plugins/trip-map"),
        ],
        Some(app),
        None,
        user.path().to_owned(),
    );
    let mut ws = Workspace::open(entries.apply(roots), false);
    ws.set_host("chat", service(&[]));
    ws.take_outbox();
    ws.take_requests();
    (user, ws)
}

fn service(copies: &[Data]) -> Data {
    let chat = map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-1".into()),
        ("status", "live".into()),
    ]);
    map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("cwd", "/mods".into()),
        ("chats", Data::List(vec![chat])),
        ("copies", Data::List(copies.to_vec())),
    ])
}

fn sent(ws: &mut Workspace, key: &str) -> Data {
    let out = ws.take_outbox();
    let found = out.iter().find(|(_, _, msg)| msg.get(key).is_some());
    found
        .unwrap_or_else(|| panic!("no {key} in {out:?}"))
        .2
        .clone()
}

#[test]
fn a_copy_is_sent_with_what_its_window_keeps() {
    let (_user, mut ws) = simple(&Entries::default());
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    ws.send("window-1#shown", "window-1#shown", "tick".into());
    ws.take_requests();
    ws.send(
        SHARE,
        SHARE,
        map([("msg", "from".into()), ("value", " Ana ".into())]),
    );
    ws.send(SHARE, SHARE, "share".into());
    let requests = ws.take_requests();
    let [(from, Request::WindowState(asked))] = &requests[..] else {
        panic!("{requests:?}");
    };
    assert_eq!(from, SHARE);
    let state = ws.window_state(&asked.of, asked.id.as_deref());
    ws.send(SHARE, SHARE, asked.answer(state, None));
    let copy = sent(&mut ws, "send_copy");
    assert_eq!(copy.get("send_copy"), Some(&"a".into()));
    assert_eq!(copy.get("from"), Some(&"Ana".into()));
    let ticked = copy
        .get("state")
        .and_then(|state| state.get("#shown")?.get("ticked"));
    assert_eq!(ticked, Some(&Data::Integer(1)));
    // Made, it goes to the system's share menu.
    let made = map([
        ("action", "send_copy".into()),
        ("reply", "share".into()),
        ("ok", true.into()),
        ("path", "/cache/a.simple".into()),
    ]);
    ws.send(SHARE, SHARE, made);
    let requests = ws.take_requests();
    assert!(
        matches!(&requests[..], [(_, Request::Share(_))]),
        "{requests:?}"
    );
    // Save keeps the chosen path in component state instead of echoing it in
    // `app:window-state`'s reply, and refuses unsolicited `kept` or `picked`
    // messages.
    ws.send(
        SHARE,
        SHARE,
        map([
            ("kept", true.into()),
            ("to", "/evil/x.simple".into()),
            ("state", Data::Map(Default::default())),
        ]),
    );
    assert!(ws.take_outbox().is_empty());

    // Reopening the share panel while `app:window-state` is pending keeps the
    // request alive so `busy` does not get stuck.
    ws.send(SHARE, SHARE, "save".into());
    assert!(matches!(&ws.take_requests()[..], [(_, Request::Pick(_))]));
    ws.send(
        SHARE,
        SHARE,
        map([("picked", true.into()), ("path", "/out/trip.simple".into())]),
    );
    let requests = ws.take_requests();
    let [(_, Request::WindowState(asked))] = &requests[..] else {
        panic!("{requests:?}");
    };
    assert_eq!(asked.reply.get("to"), None);
    ws.send(SHARE, SHARE, "toggle".into());
    ws.send(SHARE, SHARE, "open".into());
    let state = ws.window_state(&asked.of, asked.id.as_deref());
    let mut answer = asked.answer(state, None);
    if let Data::Map(fields) = &mut answer {
        fields.insert("to".into(), "/evil/ignored.simple".into());
    }
    ws.send(SHARE, SHARE, answer);
    let saved = sent(&mut ws, "send_copy");
    assert_eq!(saved.get("to"), Some(&"/out/trip.simple".into()));
    ws.send(
        SHARE,
        SHARE,
        map([
            ("action", "send_copy".into()),
            ("reply", "save".into()),
            ("ok", true.into()),
            ("path", "/out/trip.simple".into()),
        ]),
    );
    // Busy cleared, so another share works immediately.
    ws.send(SHARE, SHARE, "share".into());
    assert!(matches!(&ws.take_requests()[..], [(
        _,
        Request::WindowState(_)
    )]));

    assert!(ws.problems().is_empty(), "{:?}", ws.problems());

    // Another mod cannot message `chat-share` directly.
    ws.send(
        "window-1",
        SHARE,
        map([
            ("kept", true.into()),
            ("to", "/evil/x.simple".into()),
            ("state", Data::Map(Default::default())),
        ]),
    );
    assert!(ws.take_outbox().is_empty());
    assert!(
        ws.problems()
            .iter()
            .any(|(who, err)| *who == "window-1" && err.to_string().contains("guarded")),
        "{:?}",
        ws.problems()
    );
}

#[test]
fn a_copy_is_kept_only_once_the_user_says_so_then_shows_with_its_window() {
    let folder = tempfile::tempdir().unwrap();
    write(
        folder.path(),
        "c1/window/main.luau",
        r#"local trip_map = use "trip-map"
        return mod {
          tab = { title = "Trip", props = { tabs = { { id = "budget", title = "Budget" } } } },
          view = function(_, app, props)
            if props and props.tab == "budget" then
              return ui.text("budget tab")
            end
            return ui.column {
              ui.text(`theirs {tostring(app.chat)}`),
              trip_map { id = "trip", stops = { { name = "Lisbon", lat = 38.7, lon = -9.1, about = "Hills." } } },
            }
          end,
        }"#,
    );
    let entries = Entries::default();
    entries
        .add_received("c1", folder.path().join("c1/window"))
        .unwrap();
    let (_user, mut ws) = simple(&entries);
    // An idle `open-copy` component ignores `open_copy` replies meant for another window.
    ws.send(
        OPEN,
        OPEN,
        map([
            ("action", "open_copy".into()),
            ("reply", "open_copy".into()),
            ("ok", true.into()),
            ("copy", "c1".into()),
        ]),
    );
    assert!(ws.take_outbox().is_empty());

    ws.send(SHELL, SHELL, "open-copy".into());
    assert!(matches!(&ws.take_requests()[..], [(_, Request::Pick(_))]));
    let picked = map([
        ("picked", true.into()),
        ("paths", Data::List(vec!["/in/trip.simple".into()])),
    ]);
    ws.send(OPEN, OPEN, picked);
    let read = sent(&mut ws, "read_copy");
    // An answer about another file is not this one's.
    let about = |of: &str| {
        map([
            ("action", "read_copy".into()),
            ("reply", of.into()),
            ("ok", true.into()),
            ("title", "Trip".into()),
            ("from", "Ana".into()),
            ("messages", Data::Integer(2)),
            ("window", true.into()),
        ])
    };
    ws.send(OPEN, OPEN, about("/in/other.simple"));
    ws.send(OPEN, OPEN, "open".into());
    assert!(ws.take_outbox().is_empty());
    ws.send(OPEN, OPEN, about("/in/trip.simple"));
    assert_eq!(read.get("id"), Some(&"/in/trip.simple".into()));
    assert!(
        ws.take_outbox()
            .iter()
            .all(|(_, _, msg)| msg.get("open_copy").is_none())
    );
    ws.send(OPEN, OPEN, "open".into());
    assert_eq!(
        sent(&mut ws, "open_copy").get("open_copy"),
        Some(&"/in/trip.simple".into())
    );

    let kept = map([
        ("action", "open_copy".into()),
        ("reply", "open_copy".into()),
        ("ok", true.into()),
        ("copy", "c1".into()),
    ]);
    ws.send(OPEN, OPEN, kept);
    assert_eq!(
        sent(&mut ws, "show_copy").get("show_copy"),
        Some(&"c1".into())
    );
    let said = |who: &str, text: &str| map([("who", who.into()), ("text", text.into())]);
    let copy = map([
        ("id", "c1".into()),
        ("title", "Trip".into()),
        ("from", "Ana".into()),
        ("window", true.into()),
        (
            "messages",
            Data::List(vec![
                said("user", "Plan it"),
                said("agent", "Start in **Alfama**"),
            ]),
        ),
    ]);
    ws.set_host("chat", service(&[copy]));
    simple_plugins::sized(&mut ws, 1200, 760);
    let theirs = ws.slot("received:c1#shown").expect("its window shows");
    let drawn = format!("{:?}", theirs.view().unwrap());
    assert!(drawn.contains("theirs nil"), "{drawn}");
    assert_eq!(theirs.error(), None);
    let map_drawn = ws.slot("received:c1#shown/trip-map#trip").unwrap();
    assert_eq!(map_drawn.error(), None);
    // Side-panel tabs declared by the received window mount confined too,
    // without exposing agent actions (`+`).
    let tab_drawn = ws
        .slot("received:c1#chat-budget")
        .expect("received side-panel tab mounts");
    assert!(
        format!("{:?}", tab_drawn.view().unwrap()).contains("budget tab"),
        "{:?}",
        tab_drawn.view()
    );
    assert_eq!(tab_drawn.error(), None);
    let side = format!(
        "{:?}",
        ws.slot("shell/side-panel#side").unwrap().view().unwrap()
    );
    assert!(!side.contains("Ask the agent"), "{side}");
    let shell = format!("{:?}", ws.slot(SHELL).unwrap().view().unwrap());
    assert!(shell.contains("Plan it") && shell.contains("Alfama"));
    // No field to write to an agent in.
    assert!(ws.slot("shell/agent-chat#talk-1").is_none());
    // It is listed, and leaves as it is deleted.
    ws.send(SHELL, SHELL, "history".into());
    ws.send(LIST, LIST, map([("go", "received".into())]));
    assert!(format!("{:?}", ws.slot(LIST).unwrap().view()).contains("From Ana"));
    ws.send(LIST, LIST, map([("delete_copy", "c1".into())]));
    assert_eq!(
        sent(&mut ws, "delete_copy").get("delete_copy"),
        Some(&"c1".into())
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn non_table_received_tab_props_do_not_break_simple() {
    let folder = tempfile::tempdir().unwrap();
    write(
        folder.path(),
        "bad/window/main.luau",
        r#"return mod {
          tab = { title = "Bad", props = true },
          view = function() return ui.text("still confined") end,
        }"#,
    );
    let entries = Entries::default();
    entries
        .add_received("bad", folder.path().join("bad/window"))
        .unwrap();
    let (_user, mut ws) = simple(&entries);
    let copy = map([
        ("id", "bad".into()),
        ("title", "Bad".into()),
        ("window", true.into()),
        ("messages", Data::List(vec![])),
    ]);
    ws.set_host("chat", service(&[copy]));
    ws.send(SHELL, SHELL, map([("copy", "bad".into())]));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let theirs = ws
        .slot("received:bad#shown")
        .expect("received window mounts");
    assert_eq!(theirs.error(), None);
}

#[test]
fn a_chat_with_no_reply_yet_has_no_star_and_still_sends_a_copy_when_asked() {
    let (_user, mut ws) = simple(&Entries::default());
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    let drawn = |ws: &Workspace, key| format!("{:?}", ws.slot(key).unwrap().view().unwrap());
    let bar = drawn(&ws, SHELL);
    assert!(bar.contains("Home"), "{bar}");
    let title = "shell/ui-bookmark#versions-1";
    ws.send(title, title, "open".into());
    let form = drawn(&ws, title);
    assert!(!form.contains("Offer it over each new chat"), "{form}");
    ws.send(title, title, "cancel".into());
    assert!(!drawn(&ws, SHARE).contains("Send a copy"));
    // As File > Send a Copy does.
    ws.send(SHARE, SHARE, "open".into());
    let panel = drawn(&ws, SHARE);
    assert!(panel.contains("Nothing they do comes back"), "{panel}");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn an_ended_chat_known_only_by_its_reply_keeps_its_star() {
    let (_user, mut ws) = simple(&Entries::default());
    let mut shared = service(&[]);
    let Data::Map(fields) = &mut shared else {
        panic!("{shared:?}");
    };
    fields.insert(
        "chats".into(),
        Data::List(vec![map([
            ("id", "a".into()),
            ("owner", SHELL.into()),
            ("cwd", "/mods/window-1".into()),
            ("status", "ended".into()),
            (
                "view",
                map([("status", "idle".into()), ("reply", "Done.".into())]),
            ),
        ])]),
    );
    ws.set_host("chat", shared);
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    // In the form its title opens.
    let title = "shell/ui-bookmark#versions-1";
    ws.send(title, title, "open".into());
    let form = format!("{:?}", ws.slot(title).unwrap().view().unwrap());
    assert!(form.contains("Offer it over each new chat"), "{form}");
}

#[test]
fn live_links_follow_the_provider_across_panel_reopens() {
    let (_user, mut ws) = simple(&Entries::default());
    let status = |ws: &mut Workspace, sharing: Data, ready: bool| {
        let Data::Map(mut service) = service(&[]) else {
            panic!()
        };
        service.insert("live_links".into(), map([("a", ready.into())]));
        service.insert("sharing".into(), sharing);
        ws.set_host("chat", Data::Map(service));
    };
    let panel = |ws: &Workspace| format!("{:?}", ws.slot(SHARE).unwrap().view().unwrap());
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    ws.send(SHARE, SHARE, "toggle".into());
    // The connection is live but the provider has no usable session yet.
    assert!(!panel(&ws).contains("Create Link"));
    ws.send(SHARE, SHARE, "start-link".into());
    assert!(
        ws.take_outbox()
            .iter()
            .all(|(_, _, msg)| msg.get("live_link").is_none())
    );
    status(&mut ws, Data::Nil, false);
    assert!(panel(&ws).contains("remove waiting prompts"));
    assert!(!panel(&ws).contains("Create Link"));
    status(&mut ws, Data::Nil, true);
    assert!(panel(&ws).contains("Create Link"));
    let press = |link: &str, generation: &str| {
        map([("link", link.into()), ("generation", generation.into())])
    };
    ws.send(SHARE, SHARE, "start-link".into());
    assert_eq!(
        sent(&mut ws, "live_link").get("live_link"),
        Some(&"a".into())
    );
    status(
        &mut ws,
        map([("chat", "a".into()), ("generation", "first".into())]),
        true,
    );
    assert!(panel(&ws).contains("Connecting to the relay"));
    ws.send(SHARE, SHARE, press("copy", "first"));
    assert!(
        ws.take_outbox()
            .iter()
            .all(|(_, _, msg)| msg.get("copy_live_link").is_none())
    );
    ws.send(SHARE, SHARE, "close".into());
    status(
        &mut ws,
        map([
            ("chat", "a".into()),
            ("generation", "first".into()),
            ("expires_ms", Data::Integer(123)),
        ]),
        true,
    );
    assert!(panel(&ws).contains("Manage live link"));
    ws.send(SHARE, SHARE, "toggle".into());
    assert!(panel(&ws).contains("Stop Sharing"));
    ws.send(SHARE, SHARE, press("copy", "first"));
    let copy = sent(&mut ws, "copy_live_link");
    assert_eq!(copy.get("copy_live_link"), Some(&"a".into()));
    assert_eq!(copy.get("generation"), Some(&"first".into()));
    assert!(!panel(&ws).contains("Copied"));
    let reply = |ok: bool| {
        map([
            ("action", "copy_live_link".into()),
            ("generation", "first".into()),
            ("ok", ok.into()),
        ])
    };
    ws.send(SHARE, SHARE, reply(false));
    assert!(panel(&ws).contains("unavailable"));
    ws.send(SHARE, SHARE, press("copy", "first"));
    sent(&mut ws, "copy_live_link");
    ws.send(SHARE, SHARE, reply(true));
    assert!(panel(&ws).contains("Copied"));
    ws.send(SHARE, SHARE, press("stop", "first"));
    let stop = sent(&mut ws, "stop_sharing");
    assert_eq!(stop.get("stop_sharing"), Some(&"a".into()));
    assert_eq!(stop.get("generation"), Some(&"first".into()));
    status(
        &mut ws,
        map([
            ("chat", "a".into()),
            ("generation", "second".into()),
            ("expires_ms", Data::Integer(123)),
        ]),
        true,
    );
    ws.send(SHARE, SHARE, reply(true));
    assert!(!panel(&ws).contains("Copied"));
    for action in ["copy", "stop"] {
        ws.send(SHARE, SHARE, press(action, "first"));
    }
    assert!(ws.take_outbox().iter().all(
        |(_, _, msg)| msg.get("stop_sharing").is_none() && msg.get("copy_live_link").is_none()
    ));
    status(&mut ws, Data::Nil, true);
    assert!(panel(&ws).contains("Create Link"));
    status(&mut ws, map([("chat", "b".into())]), true);
    assert!(panel(&ws).contains("Another chat is live"));
    ws.send(SHARE, SHARE, press("stop", "first"));
    assert!(
        ws.take_outbox()
            .iter()
            .all(|(_, _, msg)| msg.get("stop_sharing").is_none())
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn the_sender_is_suggested_once_and_can_be_edited_or_cleared() {
    let (_user, mut ws) = simple(&Entries::default());
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    ws.send(SHARE, SHARE, "open".into());
    assert_eq!(
        sent(&mut ws, "share_name").get("share_name"),
        Some(&true.into())
    );
    let suggestion = map([
        ("action", "share_name".into()),
        ("ok", true.into()),
        ("name", "Ana Lee".into()),
    ]);
    ws.send("provider:chat", SHARE, suggestion.clone());
    let panel = |ws: &Workspace| format!("{:?}", ws.slot(SHARE).unwrap().view().unwrap());
    assert!(panel(&ws).contains("Ana Lee"));
    for name in ["Alex", ""] {
        ws.send(
            SHARE,
            SHARE,
            map([("msg", "from".into()), ("value", name.into())]),
        );
        ws.send(SHARE, SHARE, "close".into());
        ws.send(SHARE, SHARE, "open".into());
        assert!(
            ws.take_outbox()
                .iter()
                .all(|(_, _, msg)| msg.get("share_name").is_none())
        );
        ws.send("provider:chat", SHARE, suggestion.clone());
        assert!(!panel(&ws).contains("Ana Lee"));
        if !name.is_empty() {
            assert!(panel(&ws).contains(name));
        }
    }
    ws.take_requests();
    ws.send(SHARE, SHARE, "share".into());
    for (_, request) in ws.take_requests() {
        if let Request::WindowState(asked) = request {
            ws.send(SHARE, SHARE, asked.answer(None, None));
        }
    }
    assert!(sent(&mut ws, "send_copy").get("from").is_none());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn previewing_a_received_workflow_cannot_import_or_run_it() {
    let (_user, mut ws) = simple(&Entries::default());
    ws.send(SHELL, SHELL, "open-copy".into());
    ws.take_requests();
    ws.send(
        OPEN,
        OPEN,
        map([
            ("picked", true.into()),
            ("paths", Data::List(vec!["/in/sample.simple".into()])),
        ]),
    );
    let _ = sent(&mut ws, "read_copy");
    let text = r#"{"version":1,"title":"Trip","instructions":"Find buses"}"#;
    ws.send(
        "provider:chat",
        OPEN,
        map([
            ("action", "read_copy".into()),
            ("reply", "/in/sample.simple".into()),
            ("ok", true.into()),
            ("messages", Data::Integer(0)),
            ("title", "Trip".into()),
            ("window", true.into()),
            ("attachment", text.into()),
        ]),
    );
    ws.send(OPEN, OPEN, "import-workflow".into());
    ws.send(OPEN, OPEN, "review".into());
    let persisted = ws.slot(OPEN).unwrap().state().unwrap().unwrap();
    assert!(!format!("{persisted:?}").contains("Find buses"));
    assert!(ws.take_outbox().is_empty());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.send(OPEN, OPEN, "import-workflow".into());
    let action = sent(&mut ws, "workflow");
    assert_eq!(
        action.get("workflow").unwrap().get("text"),
        Some(&text.into())
    );
    assert_eq!(
        action.get("workflow").unwrap().get("op"),
        Some(&"receive".into())
    );
}
