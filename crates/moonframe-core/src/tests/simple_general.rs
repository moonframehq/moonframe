//! A new chat in Simple from any app (`apps/simple/components/quick-chat`):
//! its item in the macOS menu bar and its shortcut, what Settings says of them,
//! and what an agent may change in Settings.
use {
    super::{simple_plugins::simple, *},
    crate::{Command, Hotkey, Request, SHELL, StatusItem, WindowState},
};

const ITEM: &str = "shell/quick-chat#menu-bar";
const KEYS: &str = "shell/quick-chat#keys-ctrl-alt-space";
const PAGE: &str = "settings-chats";

fn asks(ws: &mut Workspace, on: bool) {
    asks_with(ws, on, None);
}

fn asks_with(ws: &mut Workspace, on: bool, keys: Option<&str>) {
    let service = Data::map([
        ("available", true.into()),
        ("chats", Data::List(vec![])),
        ("menu_bar", on.into()),
        ("new_chat_keys", keys.map_or(Data::Nil, Into::into)),
    ]);
    ws.set_host("chat", service);
    fine(ws);
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn hidden(ws: &mut Workspace, hidden: bool) {
    ws.set_window(WindowState {
        hidden,
        active: !hidden,
        ..WindowState::default()
    });
    ws.take_requests();
}

/// The commands a click on the line that sends `msg` runs.
fn click(ws: &mut Workspace, msg: &str) -> Vec<Command> {
    ws.send("app:status-item", ITEM, msg.into());
    fine(ws);
    let asked = ws.take_requests().into_iter();
    asked
        .filter_map(|(_, request)| match request {
            Request::Command(command) => Some(command),
            _ => None,
        })
        .collect()
}

fn listed(ws: &Workspace) -> bool {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    state.get("history") == Some(&true.into())
}

#[test]
fn it_is_in_the_menu_bar_only_while_asked_for() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, false);
    assert!(ws.slot(ITEM).is_none());
    ws.take_requests();
    asks(&mut ws, true);
    let shown = ws.take_requests().into_iter().any(|(from, request)| {
        from == ITEM && matches!(request, Request::StatusItem(StatusItem::Show(_)))
    });
    assert!(shown);
    // The app takes away the item of a component no window draws.
    asks(&mut ws, false);
    assert!(ws.slot(ITEM).is_none());
}

#[test]
fn it_opens_a_window_and_leaves_the_one_there_as_it_is() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, true);
    ws.send(SHELL, SHELL, "history".into());
    hidden(&mut ws, false);
    assert_eq!(click(&mut ws, "new-window"), [Command::NewWindow]);
    assert!(listed(&ws));
    assert_eq!(click(&mut ws, "show"), [Command::Activate]);
    assert!(listed(&ws));
}

#[test]
fn a_closed_window_comes_back_on_a_new_chat() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, true);
    ws.send(SHELL, SHELL, "history".into());
    hidden(&mut ws, true);
    // Show Simple has it back as it was.
    assert_eq!(click(&mut ws, "show"), [Command::Activate]);
    assert!(listed(&ws));
    assert_eq!(click(&mut ws, "new-window"), [Command::Activate]);
    assert!(!listed(&ws));
}

/// Settings outlives the last main window, and an agent may set either then.
#[test]
fn turned_on_with_the_window_closed_it_still_opens_a_new_chat() {
    for (keys, item) in [(None, ITEM), (Some("ctrl-alt-space"), KEYS)] {
        let (_dir, mut ws) = simple(&[]);
        asks(&mut ws, false);
        ws.send(SHELL, SHELL, "history".into());
        hidden(&mut ws, true);
        asks_with(&mut ws, keys.is_none(), keys);
        ws.take_requests();
        ws.send("app:hotkey", item, "new-window".into());
        fine(&ws);
        assert!(!listed(&ws), "{item}");
        assert!(
            ws.take_requests()
                .into_iter()
                .any(|(_, request)| { matches!(request, Request::Command(Command::Activate)) })
        );
    }
}

/// What the provider hears once an agent ran `command` of `name`.
fn agent(ws: &mut Workspace, name: &str, command: &str, value: &str) -> Vec<(String, Data)> {
    ws.take_outbox();
    let asked = ws.agent_question(name, command, Some(value)).is_some();
    let (to, msg) = ws.agent_command(name, command, Some(value), asked).unwrap();
    ws.send(&to, &to, msg);
    fine(ws);
    let sent = ws.take_outbox().into_iter();
    sent.map(|(to, _, msg)| (to, msg)).collect()
}

fn heard(sent: &[(String, Data)], provider: &str, field: &str) -> Option<Data> {
    let mut sent = sent.iter().filter(|(to, _)| to == provider);
    sent.find_map(|(_, msg)| msg.get(field).cloned())
}

#[test]
fn the_shortcut_is_asked_for_while_it_is_set_and_opens_a_window() {
    let (_dir, mut ws) = simple(&[]);
    asks_with(&mut ws, false, None);
    ws.take_requests();
    asks_with(&mut ws, false, Some("ctrl-alt-space"));
    let asked = ws.take_requests().into_iter().any(|(from, request)| {
        from == KEYS && matches!(request, Request::Hotkey(Hotkey::Claim { .. }))
    });
    assert!(asked);
    hidden(&mut ws, false);
    ws.send("app:hotkey", KEYS, "new-window".into());
    let ran = |ws: &mut Workspace, command: Command| {
        let mut asked = ws.take_requests().into_iter();
        asked.any(|(_, request)| matches!(request, Request::Command(one) if one == command))
    };
    assert!(ran(&mut ws, Command::NewWindow));
    // Another is another component, so it is asked for too, and the first goes.
    asks_with(&mut ws, false, Some("cmd-shift-/"));
    fine(&ws);
    assert!(ws.slot(KEYS).is_none());
    assert!(ws.take_requests().into_iter().any(|(from, request)| {
        from.starts_with("shell/quick-chat#keys-") && matches!(request, Request::Hotkey(_))
    }));
}

#[test]
fn settings_sets_both_and_so_does_an_agent() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, false);
    ws.take_outbox();
    ws.send(PAGE, PAGE, Data::map([("menu_bar", true.into())]));
    let set = [
        ("keys_field", "set".into()),
        ("keys", "ctrl-alt-space".into()),
    ];
    ws.send(PAGE, PAGE, Data::map(set));
    fine(&ws);
    let sent: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .map(|(to, _, msg)| (to, msg))
        .collect();
    assert_eq!(heard(&sent, "chat", "menu_bar"), Some(true.into()));
    assert_eq!(
        heard(&sent, "chat", "new_chat_keys"),
        Some("ctrl-alt-space".into())
    );

    let sent = agent(&mut ws, PAGE, "set_menu_bar", "off");
    assert_eq!(heard(&sent, "chat", "menu_bar"), Some(false.into()));
    assert!(agent(&mut ws, PAGE, "set_menu_bar", "maybe").is_empty());
    // As easily put back as set: nothing asks.
    let command = "set_new_chat_shortcut";
    assert!(ws.agent_question(PAGE, command, Some("f6")).is_none());
    let sent = agent(&mut ws, PAGE, "set_new_chat_shortcut", "f6");
    assert_eq!(heard(&sent, "chat", "new_chat_keys"), Some("f6".into()));
    let sent = agent(&mut ws, PAGE, "set_new_chat_shortcut", "off");
    assert_eq!(heard(&sent, "chat", "new_chat_keys"), Some(false.into()));
}

#[test]
fn an_agent_sets_what_chats_are_kept_only_after_a_yes() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, false);
    let page = "settings-chats";
    for command in [
        "delete_old_chats",
        "always_keep_favorites",
        "always_keep_chats_in_folders",
    ] {
        assert!(ws.agent_command(page, command, Some("30"), false).is_err());
    }
    let keep = |sent: &[(String, Data)]| {
        assert_eq!(heard(sent, "chat", "confirm"), Some(true.into()));
        heard(sent, "chat", "keep_chats").unwrap()
    };
    // What it leaves alone goes along as it is: the provider wants it whole.
    // Each says what it does, above all the one that deletes.
    for (command, value, told, yes) in [
        (
            "delete_old_chats",
            "30",
            "Delete chats 30 days after",
            "Delete Old Chats",
        ),
        (
            "delete_old_chats",
            "never",
            "Stop deleting old chats",
            "Stop Deleting",
        ),
        (
            "always_keep_favorites",
            "off",
            "Let favorites be deleted",
            "Stop Keeping",
        ),
        (
            "always_keep_chats_in_folders",
            "on",
            "Always keep chats in folders",
            "Always Keep",
        ),
    ] {
        let asked = ws.agent_question(page, command, Some(value)).unwrap();
        assert!(asked.asks.contains(told), "{}", asked.asks);
        assert_eq!(asked.yes.as_deref(), Some(yes));
    }
    let days = keep(&agent(&mut ws, page, "delete_old_chats", "30"));
    assert_eq!(days.get("days"), Some(&Data::Integer(30)));
    assert_eq!(days.get("favorites"), Some(&true.into()));
    assert_eq!(days.get("filed"), Some(&true.into()));
    let filed = keep(&agent(&mut ws, page, "always_keep_chats_in_folders", "off"));
    assert_eq!(filed.get("filed"), Some(&false.into()));
    assert!(agent(&mut ws, page, "delete_old_chats", "7").is_empty());
    let sent = agent(&mut ws, page, "show_examples", "off");
    assert_eq!(heard(&sent, "chat", "hide_examples"), Some(true.into()));
}

#[test]
fn an_agent_gives_chats_more_only_after_a_yes() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, false);
    let named = |name: &str| {
        Data::map([
            ("id", format!("{name}-id").into()),
            ("name", name.into()),
            ("target", format!("https://{name}.example.com").into()),
            ("source", "Claude Code".into()),
            ("enabled", true.into()),
            ("state", "sign_in".into()),
            ("auth", "oauth".into()),
            ("binding", "reviewed".into()),
        ])
    };
    ws.set_host(
        "mcp",
        Data::map([
            ("servers", Data::List(vec![named("linear")])),
            ("imports", Data::List(vec![named("notion")])),
        ]),
    );
    for (command, does) in [
        ("turn_on_mcp_server", "enable"),
        ("remove_mcp_server", "remove"),
        ("sign_in_to_mcp_server", "sign_in"),
    ] {
        let value = if does == "sign_in" {
            "linear reviewed"
        } else {
            "linear"
        };
        assert!(
            ws.agent_command("settings-connections", command, Some(value), false)
                .is_err()
        );
        let question = ws
            .agent_question("settings-connections", command, Some(value))
            .unwrap()
            .asks;
        assert!(
            question.contains("“linear”") && !question.contains(command),
            "{question}"
        );
        let sent = agent(&mut ws, "settings-connections", command, value);
        if does == "sign_in" {
            assert_eq!(heard(&sent, "mcp", "binding"), Some("reviewed".into()));
        }
        assert_eq!(heard(&sent, "mcp", does), Some("linear".into()));
    }
    let page = "settings-connections";
    // What only takes from a chat just happens.
    for (command, value, to, does, what) in [
        ("turn_off_mcp_server", "linear", "mcp", "disable", "linear"),
        (
            "take_back_account",
            "window-1 fastmail",
            "accounts",
            "revoke",
            "window-1",
        ),
    ] {
        assert!(ws.agent_question(page, command, Some(value)).is_none());
        let sent = agent(&mut ws, page, command, value);
        assert_eq!(heard(&sent, to, does), Some(what.into()), "{command}");
    }
    // Claude and Codex may each have one: the question says whose this is.
    let import = "import_mcp_server";
    let question = ws
        .agent_question(page, import, Some("notion-id"))
        .unwrap()
        .asks;
    for told in ["“notion”", "https://notion.example.com", "Claude Code"] {
        assert!(question.contains(told), "{question}");
    }
    let sent = agent(&mut ws, page, import, "notion-id");
    assert_eq!(heard(&sent, "mcp", "import"), Some("notion-id".into()));

    assert!(
        ws.agent_command(page, "allow_account", Some("window-1 fastmail"), false)
            .is_err()
    );
    for (command, does) in [("allow_account", "allow"), ("take_back_account", "revoke")] {
        let sent = agent(&mut ws, page, command, "window-1 fastmail");
        assert_eq!(heard(&sent, "accounts", does), Some("window-1".into()));
        assert_eq!(heard(&sent, "accounts", "account"), Some("fastmail".into()));
    }
    let sent = agent(&mut ws, page, "sign_out", "fastmail");
    assert_eq!(heard(&sent, "accounts", "sign_out"), Some(true.into()));
}

#[test]
fn an_agent_picks_what_simple_opens_with() {
    let (_dir, mut ws) = simple(&[]);
    asks(&mut ws, false);
    agent(&mut ws, SHELL, "open_simple_with", "new");
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("start"), Some(&"new".into()));
}
