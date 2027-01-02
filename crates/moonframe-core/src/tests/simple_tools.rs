//! The plug under a chat of Simple (`apps/simple/components/mcp-servers`): which
//! MCP servers the chat gets, a switch for each, and Settings for the rest.
use {
    super::{
        simple_plugins::{simple, simple_kept},
        *,
    },
    crate::{Request, SHELL, WindowRequest},
};

const CHAT: &str = "shell/agent-chat#talk-1";
const TOOLS: &str = "shell/agent-chat#talk-1/mcp-servers#tools-1";

/// Simple on a new chat, with an agent to have it with.
fn chatting() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&[]);
    chats(&mut ws, None);
    (dir, ws)
}

/// An agent, and its chat `a` in `window-7`, on `host` if one is named.
fn chats(ws: &mut Workspace, host: Option<&str>) {
    let mut chat = vec![
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-7".into()),
        ("status", "live".into()),
    ];
    if let Some(host) = host {
        chat.push(("host", Data::map([("name", host.into())])));
    }
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("agents", Data::List(vec!["claude".into()])),
        ("chats", Data::List(vec![Data::map(chat)])),
    ]);
    ws.set_host("chat", service);
}

fn start(ws: &mut Workspace) {
    let started = Data::map([
        ("started", Data::Integer(1)),
        ("chat", "a".into()),
        ("cwd", "/mods/window-7".into()),
        ("prompt", "Plan a trip".into()),
    ]);
    ws.send(SHELL, SHELL, started);
    fine(ws);
}

/// `off` names a server a chat does not get, by the chat's window.
fn servers(ws: &mut Workspace, listed: &[(&str, bool, &str)], off: &[(&str, &str)]) {
    let servers = listed.iter().map(|(name, on, state)| {
        Data::map([
            ("name", (*name).into()),
            ("kind", "http".into()),
            ("target", "https://example.com/mcp".into()),
            ("enabled", (*on).into()),
            ("state", (*state).into()),
            (
                "auth",
                if *name == "keyed" {
                    "bearer"
                } else {
                    "oauth"
                }
                .into(),
            ),
        ])
    });
    let preset = Data::map([
        ("id", "browsermcp".into()),
        ("name", "Browser MCP".into()),
        ("kind", "command".into()),
        ("target", "npx @browsermcp/mcp".into()),
        ("added", false.into()),
    ]);
    let off = (off.iter()).map(|(chat, name)| (*chat, Data::List(vec![(*name).into()])));
    let mcp = Data::map([
        ("chats", Data::map(off)),
        ("available", true.into()),
        ("sheprd", true.into()),
        ("active", Data::Integer(1)),
        ("servers", Data::List(servers.collect())),
        ("presets", Data::List(vec![preset])),
    ]);
    ws.set_host("mcp", mcp);
    fine(ws);
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// The button and its panel, empty while there is none.
fn drawn(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(TOOLS).unwrap().view())
}

/// What is in the panel is built only while it is open.
fn open(ws: &Workspace) -> bool {
    drawn(ws).contains("Manage connections")
}

/// The pages of Settings asked for since the last call.
fn opened(ws: &mut Workspace) -> Vec<String> {
    let asked = ws.take_requests().into_iter();
    asked
        .filter_map(|(_, request)| match request {
            Request::Window(WindowRequest::Open { name, .. }) => Some(name),
            _ => None,
        })
        .collect()
}

#[test]
fn the_plug_is_there_once_a_server_is() {
    let (_dir, mut ws) = chatting();
    servers(&mut ws, &[], &[]);
    assert!(!drawn(&ws).contains("Tools in this chat"));
    // An agent asked to show the tools leads to where one is added.
    ws.send(SHELL, SHELL, "show-tools".into());
    fine(&ws);
    assert!(drawn(&ws).contains("No MCP servers yet"));
    ws.send(TOOLS, TOOLS, "close".into());
    assert!(!open(&ws));
    servers(&mut ws, &[("linear", true, "ready")], &[]);
    assert!(drawn(&ws).contains("1 of 1 MCP servers on"));
    // Home has no message box to show them under.
    ws.send(SHELL, SHELL, "home".into());
    ws.take_requests();
    ws.send(SHELL, SHELL, "show-tools".into());
    fine(&ws);
    assert_eq!(opened(&mut ws), [crate::SETTINGS_CONNECTIONS]);
}

#[test]
fn the_panel_signs_in_and_leaves_the_rest_to_settings() {
    let (_dir, mut ws) = chatting();
    let listed = [
        ("linear", true, "ready"),
        ("notion", true, "sign_in"),
        ("sentry", false, "off"),
    ];
    servers(&mut ws, &listed, &[]);
    ws.send(SHELL, SHELL, "show-tools".into());
    fine(&ws);
    assert!(open(&ws));
    let panel = drawn(&ws);
    for shown in ["linear", "notion", "Sign In", "Off for all chats", "2 of 3"] {
        assert!(panel.contains(shown), "{shown}");
    }
    for gone in ["Browser MCP", "or a command", "trash-2"] {
        assert!(!panel.contains(gone), "{gone}");
    }
    ws.take_requests();
    ws.send(TOOLS, TOOLS, "manage".into());
    fine(&ws);
    assert_eq!(opened(&mut ws), [crate::SETTINGS_CONNECTIONS]);
    assert!(!open(&ws));
}

/// A key is typed in Settings; a browser sign-in is waited for, or ended, here.
#[test]
fn the_panel_says_what_each_server_waits_for() {
    let (_dir, mut ws) = chatting();
    let listed = [("keyed", true, "sign_in"), ("notion", true, "signing_in")];
    servers(&mut ws, &listed, &[]);
    ws.send(SHELL, SHELL, "show-tools".into());
    fine(&ws);
    let panel = drawn(&ws);
    assert!(panel.contains("Add key") && panel.contains("Cancel"));
    assert!(!panel.contains("Sign In") && !panel.contains("Sheprd"));
    asked(&mut ws);
    ws.send(TOOLS, TOOLS, Data::map([("cancel", "notion".into())]));
    let cancel = Data::map([("cancel", "notion".into()), ("id", "change".into())]);
    assert_eq!(asked(&mut ws), [cancel]);
}

/// What the `mcp` provider was sent since the last call, but `look`.
fn asked(ws: &mut Workspace) -> Vec<Data> {
    let sent = ws.take_outbox().into_iter();
    sent.filter(|(to, _, msg)| to == "mcp" && msg.get("look").is_none())
        .map(|(_, _, msg)| msg)
        .collect()
}

/// The `ask`th switch of a chat's panel.
fn switch(ask: usize, server: &str, chat: &str, on: bool) -> Data {
    Data::map([
        ("switch", server.into()),
        ("chat", chat.into()),
        ("on", on.into()),
        ("id", format!("switch:{ask}:{server}").into()),
    ])
}

#[test]
fn what_is_picked_before_a_chat_starts_is_its_own_from_then_on() {
    let (_dir, mut ws) = chatting();
    let listed = [("linear", true, "ready"), ("my notes", true, "ready")];
    servers(&mut ws, &listed, &[]);
    ws.take_outbox();
    let off = Data::map([("toggle", "my notes".into()), ("on", false.into())]);
    ws.send(TOOLS, TOOLS, off);
    let sent = ws.take_outbox();
    assert!(
        sent.iter().all(|(to, ..)| to != "mcp"),
        "it has no folder yet"
    );
    assert!(drawn(&ws).contains("1 of 2"));
    // They go with the start itself, whose answer the first prompt waits for.
    let send = Data::map([("msg", "send".into()), ("value", "Plan a trip".into())]);
    ws.send(CHAT, CHAT, send);
    let sent = ws.take_outbox();
    let starts: Vec<_> = (sent.iter())
        .filter(|(_, _, msg)| msg.get("start").is_some())
        .collect();
    assert_eq!(starts.len(), 1, "{sent:?}");
    let picked = Data::map([("my notes", false.into())]);
    assert_eq!(starts[0].2.get("servers"), Some(&picked));
    assert!(sent.iter().all(|(_, _, msg)| msg.get("prompt").is_none()));
    // A switch now would miss the start, and the chat is not there to have it.
    ws.send(SHELL, SHELL, "show-tools".into());
    assert!(drawn(&ws).contains("switch-disabled"));
    let late = Data::map([("toggle", "linear".into()), ("on", false.into())]);
    ws.send(TOOLS, TOOLS, late);
    assert_eq!(asked(&mut ws), []);
    assert!(drawn(&ws).contains("1 of 2"));
    let answer = Data::map([
        ("reply", "agent-chat-start".into()),
        ("ok", true.into()),
        ("chat", "a".into()),
        ("cwd", "/mods/window-7".into()),
    ]);
    servers(&mut ws, &listed, &[("window-7", "my notes")]);
    ws.send("provider:chat", CHAT, answer);
    fine(&ws);
    // The start saved them: nothing after it touches this chat's.
    assert_eq!(asked(&mut ws), []);
    assert!(drawn(&ws).contains("1 of 2"));
    assert!(!drawn(&ws).contains("switch-disabled"));
    // From here a switch goes straight to it.
    let on = Data::map([("toggle", "my notes".into()), ("on", true.into())]);
    ws.send(TOOLS, TOOLS, on);
    assert_eq!(asked(&mut ws), [switch(1, "my notes", "window-7", true)]);
    // The next new chat gets them all.
    ws.send(SHELL, SHELL, "new".into());
    fine(&ws);
    let next = ws
        .slot("shell/agent-chat#talk-2/mcp-servers#tools-2")
        .unwrap();
    assert!(format!("{:?}", next.view()).contains("2 of 2"));
}

#[test]
fn it_opens_from_the_list_of_chats_and_not_for_one_elsewhere() {
    let (_dir, mut ws) = chatting();
    servers(&mut ws, &[("linear", true, "ready")], &[]);
    start(&mut ws);
    ws.send(SHELL, SHELL, "history".into());
    ws.send(SHELL, SHELL, "show-tools".into());
    fine(&ws);
    assert!(open(&ws));
    ws.send(TOOLS, TOOLS, "toggle".into());
    assert!(!open(&ws));
    ws.send(TOOLS, TOOLS, "toggle".into());
    assert!(open(&ws), "as the user presses it");
    // What it runs with is that computer's.
    chats(&mut ws, Some("studio"));
    assert!(!drawn(&ws).contains("Tools in this chat"));
    ws.send(SHELL, SHELL, "show-tools".into());
    fine(&ws);
    assert!(!open(&ws));
}

#[test]
fn a_switch_that_fails_goes_back_and_says_why() {
    let (_dir, mut ws) = chatting();
    servers(&mut ws, &[("linear", true, "ready")], &[]);
    start(&mut ws);
    ws.send(TOOLS, TOOLS, "toggle".into());
    let off = Data::map([("toggle", "linear".into()), ("on", false.into())]);
    ws.send(TOOLS, TOOLS, off);
    assert!(drawn(&ws).contains("0 of 1"));
    let failed = Data::map([
        ("reply", "switch:1:linear".into()),
        ("ok", false.into()),
        ("error", "the disk is full".into()),
    ]);
    ws.send("provider:mcp", TOOLS, failed);
    fine(&ws);
    let panel = drawn(&ws);
    assert!(panel.contains("1 of 1") && panel.contains("the disk is full"));
}

#[test]
fn an_older_answer_leaves_a_newer_switch() {
    let (_dir, mut ws) = chatting();
    servers(&mut ws, &[("linear", true, "ready")], &[]);
    start(&mut ws);
    for on in [false, true, false] {
        let msg = Data::map([("toggle", "linear".into()), ("on", on.into())]);
        ws.send(TOOLS, TOOLS, msg);
    }
    let mut answer = |ask: usize| {
        let reply = Data::map([
            ("reply", format!("switch:{ask}:linear").into()),
            ("ok", true.into()),
        ]);
        ws.send("provider:mcp", TOOLS, reply);
        fine(&ws);
        drawn(&ws)
    };
    // `app.mcp` still says it is on; only the last answer hands over to it.
    assert!(answer(1).contains("0 of 1"));
    assert!(answer(2).contains("0 of 1"));
    assert!(answer(3).contains("1 of 1"));
}

#[test]
fn a_switch_works_with_what_an_older_version_saved() {
    let store = Memory::default();
    let (_dir, mut ws) = simple_kept(&[], &[], Some(Box::new(store.clone())));
    chats(&mut ws, None);
    servers(&mut ws, &[("linear", true, "ready")], &[]);
    start(&mut ws);
    ws.send(SHELL, SHELL, "home".into());
    let old = Data::map([("open", false.into()), ("busy", false.into())]);
    let mut kept = 0;
    for (key, saved) in &mut store.0.borrow_mut().0 {
        if key.ends_with("mcp-servers#tools-1") {
            *saved = old.clone();
            kept += 1;
        }
    }
    assert_eq!(kept, 1);
    let chat = Data::map([("chat", "a".into()), ("window", Data::Integer(7))]);
    ws.send(SHELL, SHELL, Data::map([("open", chat)]));
    ws.take_outbox();
    let off = Data::map([("toggle", "linear".into()), ("on", false.into())]);
    ws.send(TOOLS, TOOLS, off);
    fine(&ws);
    assert_eq!(asked(&mut ws), [switch(1, "linear", "window-7", false)]);
}

#[test]
fn a_switch_answered_while_away_shows_what_was_saved() {
    let store = Memory::default();
    let (_dir, mut ws) = simple_kept(&[], &[], Some(Box::new(store)));
    chats(&mut ws, None);
    servers(&mut ws, &[("linear", true, "ready")], &[]);
    start(&mut ws);
    let off = Data::map([("toggle", "linear".into()), ("on", false.into())]);
    ws.send(TOOLS, TOOLS, off);
    assert!(drawn(&ws).contains("0 of 1"));
    // It fails with no plug there to hear it: the chat is not shown.
    ws.send(SHELL, SHELL, "home".into());
    assert!(ws.slot(TOOLS).is_none());
    let chat = Data::map([("chat", "a".into()), ("window", Data::Integer(7))]);
    ws.send(SHELL, SHELL, Data::map([("open", chat)]));
    fine(&ws);
    assert!(drawn(&ws).contains("1 of 1"));
}

/// A server's name may be longer than a key, and have what a key may not.
#[test]
fn a_server_of_any_name_shows_in_the_panel() {
    let (_dir, mut ws) = chatting();
    let long = "s".repeat(64);
    servers(
        &mut ws,
        &[(&long, true, "ready"), ("my notes", true, "ready")],
        &[],
    );
    ws.send(SHELL, SHELL, "show-tools".into());
    fine(&ws);
    let panel = drawn(&ws);
    assert!(panel.contains(&long) && panel.contains("my notes"));
}

#[test]
fn a_server_an_agent_could_not_add_says_why() {
    let (_dir, mut ws) = simple(&[]);
    servers(&mut ws, &[], &[]);
    let failed = Data::map([
        ("reply", "agent-add".into()),
        ("ok", false.into()),
        ("error", "npx is not installed".into()),
    ]);
    ws.send("provider:mcp", SHELL, failed);
    fine(&ws);
    let shell = format!("{:?}", ws.slot(SHELL).unwrap().view());
    assert!(shell.contains("npx is not installed"));
}

/// What a word of an answer costs Simple's views, with Sheprd's most servers
/// (32). Run by hand:
/// `cargo test --release -p moonframe-core simple_streaming_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn simple_streaming_cost() {
    const ROUNDS: usize = 600;
    let words = "Some words of an answer, as an agent writes them. ".repeat(20);
    let service = |round: usize| {
        let rows = (0..40).map(|row| {
            let said = if row == 39 {
                format!("{words}{round}")
            } else {
                words.clone()
            };
            Data::map([
                ("type", "answer".into()),
                ("key", format!("r{row}").into()),
                ("text", said.into()),
            ])
        });
        let chat = Data::map([
            ("id", "a".into()),
            ("owner", SHELL.into()),
            ("cwd", "/mods/window-7".into()),
            ("status", "live".into()),
            ("view", Data::map([("rows", Data::List(rows.collect()))])),
        ]);
        Data::map([
            ("available", true.into()),
            ("default", "claude".into()),
            ("agents", Data::List(vec!["claude".into()])),
            ("chats", Data::List(vec![chat])),
        ])
    };
    let (_dir, mut ws) = simple(&[]);
    ws.set_host("chat", service(0));
    let names: Vec<String> = (0..32).map(|n| format!("server-{n}")).collect();
    let listed: Vec<_> = (names.iter())
        .map(|name| (name.as_str(), true, "ready"))
        .collect();
    servers(&mut ws, &listed, &[("window-7", "server-3")]);
    start(&mut ws);
    let mut took = Vec::new();
    for round in 1..ROUNDS + 50 {
        let service = service(round);
        let started = std::time::Instant::now();
        std::hint::black_box(ws.set_host("chat", service));
        if round >= 50 {
            took.push(started.elapsed());
        }
    }
    fine(&ws);
    took.sort();
    println!(
        "a word of an answer: median {:?}, p95 {:?}",
        took[ROUNDS / 2],
        took[ROUNDS * 95 / 100]
    );
}

#[test]
fn mcp_app_opens_only_the_selected_result_in_its_own_chat() {
    const CARD: &str = "shell/agent-chat#talk-1/mcp-app#mcp-1";
    let (_dir, mut ws) = simple_kept(&[], &["web-view"], None);
    chats(&mut ws, None);
    start(&mut ws);
    let result = |window: &str, id: &str| {
        let handle = Data::map([("server", "counter".into()), ("id", id.into())]);
        Data::map([("apps", Data::map([(window, handle)]))])
    };
    let card = |ws: &Workspace| format!("{:?}", ws.slot(CARD).unwrap().view());
    ws.set_host("mcp", result("window-8", "other"));
    fine(&ws);
    assert!(ws.slot(CARD).is_none());
    chats(&mut ws, Some("elsewhere"));
    ws.set_host("mcp", result("window-7", "first"));
    fine(&ws);
    assert!(ws.slot(CARD).is_none());
    chats(&mut ws, None);
    fine(&ws);
    assert!(card(&ws).contains("Open app"));
    assert!(!card(&ws).contains("first"));
    ws.send(CARD, CARD, "open".into());
    fine(&ws);
    assert!(card(&ws).contains("first"));
    assert!(card(&ws).contains("Sandboxed"));
    ws.set_host("mcp", result("window-7", "second"));
    fine(&ws);
    assert!(card(&ws).contains("Open app"));
    assert!(!card(&ws).contains("second"));
    ws.send(CARD, CARD, "dismiss".into());
    fine(&ws);
    assert!(!card(&ws).contains("Open app"));
}

#[test]
fn mcp_app_has_a_text_fallback_without_the_sandbox() {
    let (_dir, mut ws) = chatting();
    start(&mut ws);
    let handle = Data::map([("server", "counter".into()), ("id", "result-42".into())]);
    ws.set_host(
        "mcp",
        Data::map([("apps", Data::map([("window-7", handle)]))]),
    );
    fine(&ws);
    let card = ws.slot("shell/agent-chat#talk-1/mcp-app#mcp-1").unwrap();
    let drawn = format!("{:?}", card.view());
    assert!(drawn.contains("macOS web view"));
    assert!(!drawn.contains("Open app"));
}

#[test]
fn mcp_app_adapter_opt_in_is_bound_to_the_typed_command() {
    const FIELD: &str = "settings-connections/connection-catalogue#page/mcp-add#own";
    for changed in [false, true] {
        let (_dir, mut ws) = simple_kept(&[], &["web-view"], None);
        ws.set_host("mcp", Data::map([("available", true.into())]));
        let target = |text: &str| Data::map([("msg", "target".into()), ("value", text.into())]);
        ws.send(FIELD, FIELD, target("python3 'my counter.py'"));
        fine(&ws);
        let drawn = format!("{:?}", ws.slot(FIELD).unwrap().view());
        assert!(drawn.contains("Read interactive MCP Apps"));
        ws.send(FIELD, FIELD, "apps".into());
        if changed {
            ws.send(FIELD, FIELD, target("python3 other.py"));
        }
        ws.take_outbox();
        ws.send(FIELD, FIELD, "add".into());
        fine(&ws);
        let out = ws.take_outbox();
        let add = out
            .iter()
            .find_map(|(_, _, message)| message.get("add"))
            .unwrap();
        assert_eq!(add.get("command"), Some(&"python3".into()));
        if changed {
            assert!(add.get("apps").is_none());
        } else {
            assert_eq!(add.get("apps"), Some(&true.into()));
            assert_eq!(
                add.get("args"),
                Some(&Data::List(vec!["my counter.py".into()]))
            );
        }
    }
}
