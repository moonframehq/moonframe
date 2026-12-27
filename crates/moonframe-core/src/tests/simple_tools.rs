//! The plug under a chat of Simple (`apps/simple/components/mcp-servers`): which
//! MCP servers the chat gets, a switch for each, and Settings for the rest.
use {
    super::{simple_plugins::simple, *},
    crate::{Request, SHELL, WindowRequest},
};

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

/// What the `mcp` provider was sent since the last call, but `look`.
fn asked(ws: &mut Workspace) -> Vec<Data> {
    let sent = ws.take_outbox().into_iter();
    sent.filter(|(to, _, msg)| to == "mcp" && msg.get("look").is_none())
        .map(|(_, _, msg)| msg)
        .collect()
}

fn switch(server: &str, chat: &str, on: bool) -> Data {
    Data::map([
        ("switch", server.into()),
        ("chat", chat.into()),
        ("on", on.into()),
        ("id", format!("switch:{server}").into()),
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
    assert_eq!(asked(&mut ws), [], "it has no folder yet");
    assert!(drawn(&ws).contains("1 of 2"));
    start(&mut ws);
    // First what the last chat of that number left, then the picks.
    let forget = Data::map([("forget", "window-7".into())]);
    assert_eq!(asked(&mut ws), [
        forget,
        switch("my notes", "window-7", false)
    ]);
    let done = Data::map([("reply", "switch:my notes".into()), ("ok", true.into())]);
    servers(&mut ws, &listed, &[("window-7", "my notes")]);
    ws.send("provider:mcp", TOOLS, done);
    assert!(drawn(&ws).contains("1 of 2"));
    // From here a switch goes straight to it.
    let on = Data::map([("toggle", "my notes".into()), ("on", true.into())]);
    ws.send(TOOLS, TOOLS, on);
    assert_eq!(asked(&mut ws), [switch("my notes", "window-7", true)]);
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
    ws.send(TOOLS, TOOLS, "toggle".into());
    let off = Data::map([("toggle", "linear".into()), ("on", false.into())]);
    ws.send(TOOLS, TOOLS, off);
    assert!(drawn(&ws).contains("0 of 1"));
    let failed = Data::map([
        ("reply", "switch:linear".into()),
        ("ok", false.into()),
        ("error", "the disk is full".into()),
    ]);
    ws.send("provider:mcp", TOOLS, failed);
    fine(&ws);
    let panel = drawn(&ws);
    assert!(panel.contains("1 of 1") && panel.contains("the disk is full"));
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
