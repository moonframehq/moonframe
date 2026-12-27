//! Simple's tools button (`apps/simple/components/mcp-servers`): which MCP
//! servers are on, a switch for each, and Settings for the rest.
use {
    super::{simple_plugins::simple, *},
    crate::{Request, SHELL, WindowRequest},
};

const TOOLS: &str = "shell/mcp-servers#tools";

fn servers(ws: &mut Workspace, listed: &[(&str, bool, &str)]) {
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
    let mcp = Data::map([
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

fn open(ws: &Workspace) -> Option<Data> {
    let state = ws.slot(TOOLS)?.state()?.ok()?;
    state.get("open").cloned()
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
fn the_button_is_there_once_a_server_is() {
    let (_dir, mut ws) = simple(&[]);
    servers(&mut ws, &[]);
    assert!(!drawn(&ws).contains("Tools: "));
    // An agent asked to show the tools opens where one is added.
    ws.take_requests();
    ws.send(SHELL, SHELL, "show-tools".into());
    fine(&ws);
    assert_eq!(opened(&mut ws), ["settings-connections"]);
    servers(&mut ws, &[("linear", true, "ready")]);
    assert!(drawn(&ws).contains("Tools: "));
}

#[test]
fn the_panel_switches_and_signs_in_and_leaves_the_rest_to_settings() {
    let (_dir, mut ws) = simple(&[]);
    servers(&mut ws, &[
        ("linear", true, "ready"),
        ("notion", true, "sign_in"),
    ]);
    ws.send(SHELL, SHELL, "show-tools".into());
    fine(&ws);
    assert_eq!(open(&ws), Some(true.into()));
    let panel = drawn(&ws);
    for shown in ["linear", "notion", "Sign In", "For all chats"] {
        assert!(panel.contains(shown), "{shown}");
    }
    for gone in ["Browser MCP", "or a command", "trash-2"] {
        assert!(!panel.contains(gone), "{gone}");
    }
    ws.take_outbox();
    let switch = Data::map([("toggle", "linear".into()), ("on", false.into())]);
    ws.send(TOOLS, TOOLS, switch);
    let sent = ws.take_outbox();
    assert!(
        (sent.iter())
            .any(|(to, _, msg)| to == "mcp" && msg.get("disable") == Some(&"linear".into())),
        "{sent:?}"
    );
    ws.take_requests();
    ws.send(TOOLS, TOOLS, "manage".into());
    fine(&ws);
    assert_eq!(opened(&mut ws), [crate::SETTINGS_CONNECTIONS]);
    assert_eq!(open(&ws), Some(false.into()));
}

#[test]
fn a_server_an_agent_could_not_add_says_why() {
    let (_dir, mut ws) = simple(&[]);
    servers(&mut ws, &[]);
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
