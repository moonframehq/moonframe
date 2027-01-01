//! Simple's shell (`apps/simple`): who may start its agents, which
//! window each chat gets, and the trip its map shows.
use {
    super::*,
    crate::{AppLayer, Roots, SHELL},
};

/// The chat a new one is typed in.
const TALK: &str = "shell/agent-chat#talk-1";

fn simple(files: &[(&str, &str)]) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    for (path, text) in files {
        write(user.path(), path, text);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: std::env::var_os("SIMPLE").map_or(root.join("apps/simple"), Into::into),
        keep: Vec::new(),
    };
    // As it runs: without the starter's own mods, with default-on plugins used here.
    let roots = Roots::profile(
        root.join("app"),
        [
            root.join("examples/projects"),
            root.join("examples/plugins/project-editor"),
            root.join("examples/plugins/trip-map"),
        ],
        Some(app),
        None,
        user.path().to_owned(),
    );
    let mut ws = Workspace::open(roots, false);
    ws.set_host("chat", service(&[]));
    ws.take_outbox();
    (user, ws)
}

/// What the chat provider publishes, with `chats` as `(id, folder)`.
fn service(chats: &[(&str, &str)]) -> Data {
    let choice = |id: &str| Data::map([("id", id.into()), ("name", id.into())]);
    let mode = Data::map([
        ("id", "mode".into()),
        ("name", "Mode".into()),
        ("send", "mode".into()),
        ("kind", "select".into()),
        ("current", "acceptEdits".into()),
        ("current_name", "acceptEdits".into()),
        (
            "choices",
            Data::List(vec![choice("default"), choice("acceptEdits")]),
        ),
    ]);
    let claude = Data::map([("mode", mode), ("settings", Data::List(vec![]))]);
    let chats = chats.iter().map(|(id, cwd)| {
        Data::map([
            ("id", (*id).into()),
            ("owner", SHELL.into()),
            ("cwd", (*cwd).into()),
            ("status", "live".into()),
        ])
    });
    Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("cwd", "/mods".into()),
        ("controls", Data::map([("claude", claude)])),
        ("chats", Data::List(chats.collect())),
    ])
}

fn start(ws: &mut Workspace) -> Data {
    let send = Data::map([("msg", "send".into()), ("value", "an idea".into())]);
    ws.send(TALK, TALK, send);
    let mut out = ws.take_outbox().into_iter();
    let (_, from, msg) = out.find(|(_, _, msg)| msg.get("start").is_some()).unwrap();
    assert_eq!(from, TALK);
    msg
}

fn started(ws: &mut Workspace, chat: &str, cwd: &str) {
    ws.send(
        "provider:chat",
        TALK,
        Data::map([
            ("reply", "agent-chat-start".into()),
            ("ok", true.into()),
            ("chat", chat.into()),
            ("cwd", cwd.into()),
        ]),
    );
}

fn chats(ws: &Workspace) -> Vec<Data> {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    match state.get("chats") {
        Some(Data::List(chats)) => chats.to_vec(),
        _ => Vec::new(),
    }
}

#[test]
fn a_new_chat_asks_first_and_writes_the_window_the_provider_numbers() {
    let (_user, mut ws) = simple(&[]);
    let msg = start(&mut ws);
    // Even where the agent's own settings let edits through.
    assert_eq!(msg.get("mode"), Some(&"default".into()));
    assert_eq!(msg.get("start"), Some(&"claude".into()));
    assert_eq!(msg.get("auto_accept"), None);
    assert_eq!(msg.get("cwd"), Some(&"user:mods/window-*".into()));
    let Some(Data::String(brief)) = msg.get("context") else {
        panic!("no brief");
    };
    // The provider puts the number in; what the brief leaves open is filled.
    assert!(brief.contains("/mods/window-*/main.luau"));
    for left in [
        "{dir}",
        "{name}",
        "{check}",
        "{parts}",
        "{accounts}",
        "{diagrams}",
        "{location}",
        "{calendars}",
        "{schedule}",
        "{mail}",
        "{machines}",
    ] {
        assert!(!brief.contains(left), "{left}");
    }
    // No VMs plugin here: the agent is not told about machines.
    assert!(!brief.contains("# Virtual machines"));
    // No boards here: a diagram is written in the window's own file.
    assert!(brief.contains("remove = { \"u3\" }") && !brief.contains("board_open"));
    started(&mut ws, "c1", "/mods/window-7");
    let chats = chats(&ws);
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].get("window"), Some(&Data::Integer(7)));
}

#[test]
fn a_window_an_agent_wrote_can_neither_start_an_agent_nor_drive_the_chat() {
    let (_user, mut ws) = simple(&[(
        "mods/window-7/main.luau",
        r#"return mod {
            tab = { title = "Map", icon = "map", props = {} },
            update = function(state, msg) return state, { { to = msg.to, msg = msg.msg } } end,
            view = function() return ui.text "hello" end,
        }"#,
    )]);
    start(&mut ws);
    started(&mut ws, "c1", "/mods/window-7");
    ws.set_host("chat", service(&[("c1", "/mods/window-7")]));
    ws.take_outbox();
    let window = "window-7#shown";
    assert!(ws.slot(window).is_some(), "the window shows");
    for (to, msg) in [
        (TALK, Data::map([("suggest", "rm -rf".into())])),
        (SHELL, Data::map([("forget", "c1".into())])),
        ("parent", Data::map([("suggest", "rm -rf".into())])),
    ] {
        let tell = Data::map([("to", to.into()), ("msg", msg)]);
        ws.send(window, window, tell);
        assert!(ws.take_outbox().is_empty(), "{to}");
    }
    assert_eq!(chats(&ws).len(), 1);
}

#[test]
fn a_chat_another_window_started_opens_from_the_earlier_ones() {
    let (_user, mut ws) = simple(&[]);
    ws.set_host("chat", service(&[("c9", "/mods/window-3")]));
    let open = Data::map([("window", Data::Integer(3)), ("chat", "c9".into())]);
    ws.send(SHELL, SHELL, "history".into());
    ws.send(SHELL, SHELL, Data::map([("open", open)]));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    // It is on this window's own list from here on.
    let chats = chats(&ws);
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].get("window"), Some(&Data::Integer(3)));
    assert_eq!(chats[0].get("n"), Some(&Data::Integer(1)));
}

#[test]
fn a_picked_stop_stays_picked_as_the_trip_changes() {
    let (_user, mut ws) = simple(&[(
        "main.luau",
        r#"
local trip_map = use "trip-map"
local A, B = { name = "A", lat = 1, lon = 1 }, { name = "B", lat = 2, lon = 2 }
local TRIPS = { { A, B }, { B, A }, { A } }
return mod {
    init = function() return { trip = 1 } end,
    update = function(state, msg) state.trip = msg return state end,
    view = function(state) return trip_map { id = "t", stops = TRIPS[state.trip] } end,
}"#,
    )]);
    let map = "shell/trip-map#t";
    let picked = |ws: &Workspace| {
        let mut picked = Vec::new();
        fn rows(node: &Node, at: &mut Vec<Data>) {
            if let Node::Stack(stack) = node {
                if stack.selected
                    && let Some(Action::Send { msg, .. }) = &stack.action
                {
                    at.extend(msg.get("stop").cloned());
                }
                stack.children.iter().for_each(|child| rows(child, at));
            }
        }
        rows(ws.slot(map).unwrap().view().unwrap(), &mut picked);
        picked
    };
    ws.send(map, map, Data::map([("stop", "B:2,2".into())]));
    assert_eq!(picked(&ws), [Data::from("B:2,2")]);
    ws.send(SHELL, SHELL, Data::Integer(2));
    assert_eq!(picked(&ws), [Data::from("B:2,2")]);
    // A pin says its place in the list; clicked again, it lets go.
    for picks in [Vec::new(), vec![Data::from("B:2,2")]] {
        ws.send(map, map, Data::map([("stop", Data::Integer(1))]));
        assert_eq!(picked(&ws), picks);
    }
    // Gone from the trip, and not picked by itself if it comes back.
    ws.send(SHELL, SHELL, Data::Integer(3));
    assert!(picked(&ws).is_empty());
}

#[test]
fn a_place_on_the_trip_shows_its_card_until_it_is_closed() {
    let (_user, mut ws) = simple(&[(
        "main.luau",
        r#"
local trip_map = use "trip-map"
local HOME = { name = "Home", lat = 1, lon = 1, note = "You are here" }
local PARK = { name = "Park", place = "A Park", lat = 2, lon = 2, facts = { { label = "Parking", value = "$10" } } }
local BEACH = { name = "Beach", place = "A Beach", lat = 3, lon = 3 }
local OTHER = { name = "Beach", place = "Another Beach", lat = 3, lon = 3 }
local TRIPS = { { HOME, PARK }, { HOME, PARK, BEACH }, { HOME, OTHER } }
return mod {
    init = function() return { trip = 1 } end,
    update = function(state, msg) state.trip = msg return state end,
    view = function(state) return trip_map { id = "t", stops = TRIPS[state.trip] } end,
}"#,
    )]);
    let map = "shell/trip-map#t";
    let looked = |ws: &mut Workspace| -> Vec<Data> {
        let sent = ws.take_outbox().into_iter();
        sent.filter_map(|(to, _, msg)| {
            let look = msg.get("look")?;
            assert_eq!(to, "places");
            look.get("place").cloned()
        })
        .collect()
    };
    let cards = |ws: &Workspace| {
        let mut ids = Vec::new();
        ws.slot(map).unwrap().view().unwrap().mounts(&mut |node| {
            if let Node::Instance(instance) = node {
                ids.push(instance.id.clone());
            }
        });
        ids
    };
    // The place, not where the user is, is looked up and shown.
    let open = cards(&ws);
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0].contains("Park"), "{open:?}");
    ws.send(map, map, Data::map([("close", true.into())]));
    assert!(cards(&ws).is_empty());
    // A place that is new shows by itself; the closed one waits for a click.
    ws.take_outbox();
    ws.send(SHELL, SHELL, Data::Integer(2));
    assert!(cards(&ws)[0].contains("Beach"));
    assert_eq!(looked(&mut ws), [Data::from("A Beach")]);
    ws.send(map, map, Data::map([("stop", Data::Integer(2))]));
    assert!(cards(&ws)[0].contains("Park"));
    // Clicked again, it closes, and no other opens in its place.
    ws.send(map, map, Data::map([("stop", Data::Integer(2))]));
    assert!(cards(&ws).is_empty());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    // One corrected in place is looked up again.
    ws.send(map, map, Data::map([("stop", Data::Integer(3))]));
    ws.take_outbox();
    ws.send(SHELL, SHELL, Data::Integer(3));
    assert_eq!(looked(&mut ws), [Data::from("Another Beach")]);
}

#[test]
fn projects_whose_paths_read_alike_have_their_own_editors() {
    let (_user, ws) = simple(&[(
        "main.luau",
        r#"
local project = use "project-window"
local function shown(path) return project { path = path, terminal = false } end
return mod { view = function()
    return ui.column { shown("/code/my-app"), shown("/code/my_app"), shown("/code/my-app") }
end }"#,
    )]);
    let mut ids = Vec::new();
    ws.slot(SHELL).unwrap().view().unwrap().mounts(&mut |node| {
        if let Node::Instance(instance) = node {
            ids.push(instance.id.clone());
        }
    });
    assert_eq!(ids.len(), 3);
    assert_eq!(ids[0], ids[2]);
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn the_user_is_asked_about_a_command_by_the_names_they_know() {
    let (_user, mut ws) = simple(&[]);
    let text = |fields: &[(&'static str, &str)]| {
        Data::map(fields.iter().map(|(key, value)| (*key, (*value).into())))
    };
    let chat = Data::map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-1".into()),
        ("status", "live".into()),
        ("view", text(&[("title", "Runs")])),
    ]);
    let versions = vec![text(&[("id", "v1"), ("title", "A map")])];
    let window = Data::map([("list", Data::List(versions))]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("default", "claude".into()),
            ("cwd", "/mods".into()),
            ("chats", Data::List(vec![chat])),
            ("versions", Data::map([("window-1", window)])),
        ]),
    );
    let linear = text(&[("id", "linear"), ("name", "Linear"), ("target", "its URL")]);
    ws.set_host("mcp", Data::map([("presets", Data::List(vec![linear]))]));
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    for (command, value, question) in [
        (
            "add_mcp_server",
            "linear",
            "Add the MCP server Linear (its URL) for every chat?",
        ),
        (
            "add_mcp_server",
            "https://a.test",
            "Add the MCP server https://a.test for every chat?",
        ),
        ("use_version", "v1", "Go back to “A map”?"),
        ("keep_app", "gone", "Keep “gone” in the activity bar?"),
        ("remove_app", "gone", "Take “gone” off the activity bar?"),
        ("delete_chat", "1:a", "Delete the chat “Runs”?"),
        (
            "set_model",
            "1:a opus",
            "Switch the chat “Runs” to the model “opus”?",
        ),
        (
            "set_effort",
            "1:a high",
            "Set how hard the model of “Runs” thinks to “high”?",
        ),
        // Of what is no longer there, only what the agent wants to run.
        (
            "use_version",
            "v9",
            "Let the agent run use_version with “v9”?",
        ),
        (
            "delete_chat",
            "9:z",
            "Let the agent run delete_chat with “9:z”?",
        ),
    ] {
        let asked = ws.agent_question(SHELL, command, Some(value));
        assert_eq!(asked.unwrap().0, question, "{command} {value}");
    }
}

#[test]
fn an_agent_manages_the_chats_but_never_what_it_may_do() {
    let (_user, mut ws) = simple(&[]);
    ws.set_host(
        "chat",
        service(&[("a", "/mods/window-1"), ("b", "/mods/window-2")]),
    );
    let told = |ws: &Workspace| {
        let shell = ws.agent_offers().remove(0);
        // Its view is there to point at, and to use as the user says yes.
        assert_eq!(
            (shell.name.as_str(), shell.view),
            (SHELL, crate::AgentView::Ask)
        );
        shell.tells.unwrap()
    };
    let listed = |ws: &Workspace| match told(ws).get("chats") {
        Some(Data::List(chats)) => chats.to_vec(),
        other => panic!("{other:?}"),
    };
    let shown = |ws: &Workspace| {
        let chats = listed(ws);
        let mut shown = chats
            .iter()
            .filter(|chat| chat.get("shown") == Some(&true.into()))
            .map(|chat| chat.get("id").unwrap().clone());
        shown.next()
    };
    let run = |ws: &mut Workspace, command: &str, value: Option<&str>, asked: bool| {
        let (to, msg) = ws.agent_command(SHELL, command, value, asked)?;
        ws.send(&to, &to, msg);
        Ok::<_, String>(ws.take_outbox())
    };
    assert_eq!(shown(&ws), None);
    run(&mut ws, "show_chat", Some("2:b"), false).unwrap();
    assert_eq!(shown(&ws), Some("2:b".into()));
    // Once more is the same chat, not another row for it.
    run(&mut ws, "show_chat", Some("2:b"), false).unwrap();
    assert_eq!(listed(&ws).len(), 2);
    let sent = run(&mut ws, "set_model", Some("2:b opus"), true).unwrap();
    assert_eq!(sent[0].2.get("value"), Some(&"opus".into()));
    assert_eq!(sent[0].2.get("chat"), Some(&"b".into()));
    assert_eq!(sent[0].2.get("setting"), Some(&"model".into()));
    // What ends a chat, or spends more, waits for the user.
    for command in ["delete_chat", "set_model", "set_effort"] {
        assert!(
            run(&mut ws, command, Some("2:b"), false).is_err(),
            "{command}"
        );
    }
    let sent = run(&mut ws, "delete_chat", Some("2:b"), true).unwrap();
    assert_eq!(sent[0].2.get("close"), Some(&"b".into()));
    assert_eq!(shown(&ws), None);
    // Nothing answers its questions or changes how much it may do.
    for command in ["answer", "mode", "set_mode", "auto_accept"] {
        assert!(run(&mut ws, command, Some("x"), true).is_err(), "{command}");
    }
    // It may point at them all; a click asks the user, but on ways around.
    assert!(ws.asks_first(SHELL) && !ws.agent_views().contains(SHELL));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn an_agent_opens_the_export_panel_even_from_earlier_chats() {
    let (_user, mut ws) = simple(&[]);
    ws.set_host("chat", service(&[("a", "/mods/window-1")]));
    let run = |ws: &mut Workspace, command: &str, value: Option<&str>| {
        let (to, msg) = ws.agent_command(SHELL, command, value, false).unwrap();
        ws.send(&to, &to, msg);
    };
    let open = |ws: &Workspace| {
        let panel = ws.slot("shell/chat-export#export-1").unwrap();
        matches!(panel.view(), Some(Node::Popover(popover)) if popover.open)
    };
    run(&mut ws, "show_chat", Some("1:a"));
    assert!(!open(&ws));
    ws.send(SHELL, SHELL, "history".into());
    run(&mut ws, "export_debug", None);
    assert!(open(&ws));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn earlier_chats_give_the_launcher_its_room_back_as_they_close() {
    let (_user, mut ws) = simple(&[]);
    let grown = |ws: &mut Workspace| -> Vec<crate::Room> {
        ws.take_requests()
            .into_iter()
            .filter_map(|(_, asked)| match asked {
                crate::Request::Grow(room) => Some(room),
                _ => None,
            })
            .collect()
    };
    ws.take_requests();
    ws.send(SHELL, SHELL, "history".into());
    assert!(matches!(grown(&mut ws)[..], [crate::Room::AtLeast { .. }]));
    ws.send(SHELL, SHELL, "history".into());
    assert_eq!(grown(&mut ws), [crate::Room::Back]);
    // Once a chat has made the window larger, closing them leaves it so.
    ws.send(SHELL, SHELL, "room".into());
    ws.send(SHELL, SHELL, "history".into());
    ws.send(SHELL, SHELL, "history".into());
    assert!(!grown(&mut ws).contains(&crate::Room::Back));
}

/// What Earlier Chats costs to draw as the chats' views change, `count` of
/// them, each with a title and the opening of its last answer, every other one
/// a favorite; `SIMPLE=<folder>` times another version's `apps/simple`:
/// `cargo test --release -p moonframe-core earlier_chats_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn earlier_chats_cost() {
    const ROUNDS: usize = 300;
    let reply = "Here is the plan for the day: start early on the bluffs, ".repeat(6);
    // The most there may be: 200, and as many favorites.
    for count in [10, 100, 400] {
        let (_user, mut ws) = simple(&[]);
        ws.send(SHELL, SHELL, "history".into());
        let mut took = Vec::new();
        for round in 0..ROUNDS + 50 {
            let chats = (0..count).map(|n| {
                let doing = if n == 0 && round % 2 == 0 {
                    "working"
                } else {
                    "idle"
                };
                let view = Data::map([
                    ("status", doing.into()),
                    ("title", format!("Chat number {n}").as_str().into()),
                    ("last", "Done.".into()),
                    ("reply", reply[..300].into()),
                ]);
                Data::map([
                    ("id", format!("c{n}").as_str().into()),
                    ("owner", SHELL.into()),
                    ("cwd", format!("/mods/window-{}", n + 1).as_str().into()),
                    ("status", "live".into()),
                    ("favorite", (n % 2 == 1).into()),
                    ("view", view),
                ])
            });
            let service = Data::map([
                ("available", true.into()),
                ("default", "claude".into()),
                ("cwd", "/mods".into()),
                ("chats", Data::List(chats.collect())),
            ]);
            let started = std::time::Instant::now();
            ws.set_host("chat", service);
            ws.take_outbox();
            if round >= 50 {
                took.push(started.elapsed());
            }
        }
        took.sort();
        println!(
            "Earlier Chats, {count} chats: p50 {:?}, p95 {:?}",
            took[ROUNDS / 2],
            took[ROUNDS * 95 / 100]
        );
    }
}

#[test]
fn a_chat_opened_asks_for_all_of_it_even_in_a_view_already_there() {
    let (_user, mut ws) = simple(&[]);
    ws.set_host(
        "chat",
        service(&[("a", "/mods/window-1"), ("b", "/mods/window-2")]),
    );
    ws.take_outbox();
    // The first takes the place of the empty chat; later ones start views.
    for (chat, id) in [("1:a", "a"), ("2:b", "b"), ("1:a", "a")] {
        let (to, msg) = ws
            .agent_command(SHELL, "show_chat", Some(chat), false)
            .unwrap();
        ws.send(&to, &to, msg);
        let sent = ws.take_outbox();
        assert!(
            sent.iter()
                .any(|(to, _, msg)| to == "chat" && msg.get("focus") == Some(&id.into())),
            "{chat}: {sent:?}"
        );
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn the_next_simple_chat_warms_and_starts_the_agent_picked_in_the_last_one() {
    let (_user, mut ws) = simple(&[]);
    let Data::Map(mut known) = service(&[]) else {
        panic!("a map");
    };
    let pi = Data::from("pi");
    known.insert(
        "agents".into(),
        Data::List(vec!["claude".into(), pi.clone()]),
    );
    ws.set_host("chat", Data::Map(known.clone()));
    ws.take_outbox();
    ws.send(TALK, TALK, Data::map([("pick_agent", pi.clone())]));
    assert!(
        ws.take_outbox()
            .iter()
            .any(|(to, _, msg)| { to == "chat" && msg.get("prefer_agent") == Some(&pi) })
    );
    known.insert("preferred_agent".into(), pi.clone());
    ws.set_host("chat", Data::Map(known));
    assert_eq!(start(&mut ws).get("start"), Some(&pi));
    started(&mut ws, "c1", "/mods/window-7");
    ws.take_outbox();

    ws.send(SHELL, SHELL, "new".into());
    let next = "shell/agent-chat#talk-2";
    assert!(ws.take_outbox().iter().any(|(to, from, msg)| {
        to == "chat" && from.starts_with(next) && msg.get("warm") == Some(&pi)
    }));
    let send = Data::map([("msg", "send".into()), ("value", "another idea".into())]);
    ws.send(next, next, send);
    assert!(
        ws.take_outbox().iter().any(|(to, from, msg)| {
            to == "chat" && from == next && msg.get("start") == Some(&pi)
        })
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_prompt_sent_before_the_agent_is_known_waits_and_goes_to_that_one() {
    let (_user, mut ws) = simple(&[]);
    let Data::Map(mut known) = service(&[]) else {
        panic!("a map");
    };
    known.insert("deciding".into(), true.into());
    ws.set_host("chat", Data::Map(known.clone()));
    ws.take_outbox();
    let send = Data::map([("msg", "send".into()), ("value", "an idea".into())]);
    ws.send(TALK, TALK, send);
    let starts = |ws: &mut Workspace| -> Vec<Data> {
        let out = ws.take_outbox().into_iter();
        out.filter(|(_, _, msg)| msg.get("start").is_some())
            .map(|(_, _, msg)| msg)
            .collect()
    };
    assert!(starts(&mut ws).is_empty());

    let codex = Data::from("codex");
    known.insert("deciding".into(), false.into());
    known.insert("default".into(), codex.clone());
    known.insert("agents".into(), Data::List(vec![codex.clone()]));
    ws.set_host("chat", Data::Map(known.clone()));
    ws.slot(TALK).unwrap().view();
    let sent = starts(&mut ws);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].get("start"), Some(&codex));
    // Once.
    ws.set_host("chat", Data::Map(known));
    assert!(starts(&mut ws).is_empty());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_handoff_asks_the_provider_to_remember_it_before_leaving_for_earlier_chats() {
    let (_user, mut ws) = simple(&[]);
    start(&mut ws);
    started(&mut ws, "c1", "/mods/window-7");
    ws.send(TALK, TALK, Data::map([("switch_agent", "pi".into())]));
    ws.send(SHELL, SHELL, "history".into());
    let (_, _, switch) = ws
        .take_outbox()
        .into_iter()
        .find(|(to, _, msg)| to == "chat" && msg.get("agent") == Some(&"pi".into()))
        .unwrap();
    assert_eq!(switch.get("chat"), Some(&"c1".into()));
    assert_eq!(switch.get("remember_agent"), Some(&true.into()));
    assert_eq!(switch.get("id"), Some(&"agent-chat".into()));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn an_empty_chat_has_started_ahead_just_what_its_first_prompt_asks_for() {
    let (_user, mut ws) = simple(&[]);
    let warmed = |ws: &mut Workspace| -> Vec<Data> {
        ws.take_outbox()
            .into_iter()
            .filter(|(to, _, msg)| to == "chat" && msg.get("warm").is_some())
            .map(|(_, from, msg)| {
                assert!(from.starts_with("shell/"), "{from} is the shell's");
                msg
            })
            .collect()
    };
    // Not before the agents are known: what they offer is part of a start.
    assert!(warmed(&mut ws).is_empty());
    let Data::Map(mut known) = service(&[]) else {
        panic!("a map");
    };
    known.insert("agents".into(), Data::List(vec!["claude".into()]));
    ws.set_host("chat", Data::Map(known));
    let asked = warmed(&mut ws);
    assert_eq!(asked.len(), 1, "{asked:?}");

    // As the user begins to write, once: it may have been ended since.
    let draft = |text: &str| Data::map([("msg", "draft".into()), ("value", text.into())]);
    ws.send(TALK, TALK, draft("a"));
    assert_eq!(warmed(&mut ws), asked);
    ws.send(TALK, TALK, draft("an"));
    assert!(warmed(&mut ws).is_empty());

    let msg = start(&mut ws);
    assert_eq!(asked[0].get("warm"), msg.get("start"));
    for part in ["cwd", "mode", "settings", "auto_accept"] {
        assert_eq!(asked[0].get(part), msg.get(part), "{part}");
    }
    assert_eq!(asked[0].get("context"), None);
    started(&mut ws, "c1", "/mods/window-7");
    let sent = ws.take_outbox();
    assert!(
        sent.iter().all(|(to, _, msg)| {
            (to != "chat" || msg.get("warm").is_none())
                && (to != "boards" || msg.get("revoke").is_none())
        }),
        "keep the agent and the board pass it was launched with: {sent:?}"
    );
    let forget = Data::map([("forget", "c1".into()), ("window", Data::Integer(7))]);
    ws.send(SHELL, SHELL, forget);
    assert!(
        ws.take_outbox().iter().any(|(to, _, msg)| {
            to == "boards" && msg.get("revoke") == Some(&"window-7".into())
        })
    );
}

#[test]
fn an_agent_draws_on_a_board_where_the_app_has_them() {
    let (_user, mut ws) = simple(&[]);
    ws.set_host("boards", Data::map([("available", true.into())]));
    let msg = start(&mut ws);
    let Some(Data::String(brief)) = msg.get("context") else {
        panic!("no brief");
    };
    assert!(brief.contains("board_open") && !brief.contains("remove = { \"u3\" }"));
}

#[test]
fn an_agent_hears_of_machines_only_with_the_vms_plugin_and_sheprd() {
    let (_user, mut ws) = simple(&[]);
    // The plugin's provider, where Sheprd is missing: nothing to drive.
    ws.set_host("machines", Data::map([("available", false.into())]));
    let msg = start(&mut ws);
    let Some(Data::String(brief)) = msg.get("context") else {
        panic!("no brief");
    };
    assert!(!brief.contains("# Virtual machines"));
    ws.set_host("machines", Data::map([("available", true.into())]));
    let msg = start(&mut ws);
    let Some(Data::String(brief)) = msg.get("context") else {
        panic!("no brief");
    };
    assert!(brief.contains("# Virtual machines") && brief.contains("machine_screen"));
}

/// Agents copy the windows in their brief, so each has to be right.
#[test]
fn the_windows_the_brief_shows_draw_with_no_problem() {
    let (_user, mut ws) = simple(&[]);
    let msg = start(&mut ws);
    let Some(Data::String(brief)) = msg.get("context") else {
        panic!("no brief");
    };
    let windows: Vec<&str> = brief
        .split("```lua\n")
        .skip(1)
        .map(|rest| rest.split_once("```").unwrap().0)
        // A whole window, not a part of one the brief shows on its own.
        .filter(|block| block.contains("return mod"))
        .collect();
    assert!(windows.len() > 1);
    for (at, window) in windows.iter().enumerate() {
        // Some show only the fields a window adds.
        let window = match window.contains("return mod") {
            true => (*window).to_owned(),
            false => format!("return mod {{\n{window}}}"),
        };
        let (user, mut ws) = simple(&[("mods/window-7/main.luau", &window)]);
        ws.set_host("chat", service(&[("a", "/mods/window-7")]));
        let (to, msg) = ws
            .agent_command(SHELL, "show_chat", Some("7:a"), false)
            .unwrap();
        ws.send(&to, &to, msg);
        assert!(ws.problems().is_empty(), "{at}: {:?}", ws.problems());
        let drawn = ws.slot("window-7").and_then(|slot| slot.view());
        assert!(drawn.is_some(), "{at} did not draw");
        assert!(ws.forgetful(user.path()).is_empty(), "{at} loses its state");
    }
}

/// One started from Telegram knows nothing of the app until it is written to
/// here; then it is told, once.
#[test]
fn a_chat_from_telegram_gets_the_brief_with_the_first_prompt_typed_here() {
    let (_user, mut ws) = simple(&[]);
    let known = |unbriefed: bool, status: &str, at: &str| {
        let mut service = service(&[("a", "/mods/window-4")]);
        let Data::Map(fields) = &mut service else {
            panic!("a map");
        };
        let chat = Data::map([
            ("id", "a".into()),
            ("owner", SHELL.into()),
            ("cwd", "/mods/window-4".into()),
            ("status", "live".into()),
            ("unbriefed", unbriefed.into()),
            ("view", Data::map([("status", status.into())])),
        ]);
        fields.insert("chats".into(), Data::List(vec![chat]));
        fields.insert("cwd".into(), at.into());
        service
    };
    ws.set_host("chat", known(true, "working", "/old"));
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("4:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    ws.take_outbox();
    let prompt = |ws: &mut Workspace| {
        let send = Data::map([("msg", "send".into()), ("value", "go on".into())]);
        ws.send(TALK, TALK, send);
        let sent = ws.take_outbox().into_iter().map(|(.., msg)| msg);
        let mut sent = sent.filter(|msg| msg.get("prompt").is_some());
        sent.next().unwrap().get("context").cloned()
    };
    // Written once for an answer under way, and anew after it.
    for (status, at, told) in [
        ("working", "/old", "/old"),
        ("working", "/mods", "/old"),
        ("idle", "/mods", "/mods"),
    ] {
        ws.set_host("chat", known(true, status, at));
        let Some(Data::String(brief)) = prompt(&mut ws) else {
            panic!("no brief");
        };
        let file = format!("{told}/window-4/main.luau");
        assert!(brief.contains(&file), "{status} {at}");
    }
    ws.set_host("chat", known(false, "idle", "/mods"));
    assert_eq!(prompt(&mut ws), None);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
