//! The skill for agents outside Simple: its row and dialog in Settings
//! (`components/skill-setting`), the card in a chat (`components/skill-offer`)
//! and what the chat's own agent is told of it. The provider decides
//! (crates/moonframe-agent-skill).
use {
    super::{simple_plugins::simple, *},
    crate::{Platform, SHELL, WindowState},
};

const PAGE: &str = "settings-general";
const SETTING: &str = "settings-general/skill-setting#skill";
const TALK: &str = "shell/agent-chat#talk-1";

fn skill(claude: &str, agents: &str, offer: bool) -> Data {
    let place = |id: &str, name: &str, state: &str| {
        Data::map([
            ("id", id.into()),
            ("name", name.into()),
            ("path", format!("~/.{id}/skills/simple-plugins").into()),
            ("state", state.into()),
        ])
    };
    Data::map([
        ("available", true.into()),
        ("offer", offer.into()),
        (
            "places",
            Data::List(vec![
                place("claude", "Claude Code", claude),
                place("agents", "Codex and others", agents),
            ]),
        ),
    ])
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn publish(ws: &mut Workspace, skill: Data) {
    ws.set_host("agent_skill", skill);
    fine(ws);
}

fn lines(ws: &Workspace, slot: &str) -> String {
    ws.view_tree(slot, &|_| true, &|_, _| None).unwrap().lines()
}

/// What the provider heard since the last call, and from where.
fn asked(ws: &mut Workspace) -> Vec<(String, Data)> {
    let out = ws.take_outbox().into_iter();
    out.filter(|(to, ..)| to == "agent_skill")
        .map(|(_, from, msg)| (from, msg))
        .collect()
}

fn tell(ws: &mut Workspace, msg: Data) -> Vec<(String, Data)> {
    ws.send(SETTING, SETTING, msg);
    fine(ws);
    asked(ws)
}

fn page(platform: Platform) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&[]);
    ws.set_window(WindowState {
        platform,
        ..WindowState::default()
    });
    publish(&mut ws, skill("missing", "missing", false));
    let _ = lines(&ws, PAGE);
    ws.take_outbox();
    (dir, ws)
}

#[test]
fn the_dialog_installs_for_the_agents_left_ticked() {
    let (_dir, mut ws) = page(Platform::Macos);
    assert!(lines(&ws, PAGE).contains("Install…"));
    tell(&mut ws, "open".into());
    let skip = tell(&mut ws, Data::map([("skip", "claude".into())]));
    assert!(skip.is_empty());
    let install = tell(&mut ws, "install".into());
    let agents = Data::List(vec!["agents".into()]);
    assert_eq!(install, [(
        SETTING.to_owned(),
        Data::map([("install", agents)])
    )]);

    // With none ticked there is nothing to do.
    tell(&mut ws, Data::map([("skip", "agents".into())]));
    assert!(tell(&mut ws, "install".into()).is_empty());
}

#[test]
fn the_row_says_who_has_it() {
    let (_dir, mut ws) = page(Platform::Macos);
    publish(&mut ws, skill("installed", "yours", false));
    let shown = lines(&ws, PAGE);
    assert!(shown.contains("Claude Code can build plugins"), "{shown}");
    assert!(!shown.contains("Install…"));
}

#[test]
fn it_is_there_on_linux_too() {
    let (_dir, ws) = page(Platform::Linux);
    assert!(lines(&ws, PAGE).contains("Agent skill"));
}

/// Shows chat `a`, whose agent is `status`, with `count` rows said.
fn chat(ws: &mut Workspace, status: &str, count: usize) {
    let row = |index: usize| {
        Data::map([
            ("key", format!("r{index}").into()),
            ("type", "text".into()),
            ("text", "Done.".into()),
        ])
    };
    let view = Data::map([
        ("status", status.into()),
        ("title", "Trains".into()),
        ("rows", Data::List((0..count).map(row).collect())),
    ]);
    let chat = Data::map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-1".into()),
        ("status", "live".into()),
        ("view", view),
    ]);
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("cwd", "/mods".into()),
        ("chats", Data::List(vec![chat])),
    ]);
    ws.set_host("chat", service);
    fine(ws);
}

#[test]
fn a_chat_looks_as_its_turn_ends_and_shows_the_card_only_when_offered() {
    let (_dir, mut ws) = simple(&[]);
    publish(&mut ws, skill("missing", "missing", false));
    chat(&mut ws, "working", 1);
    let open = Data::map([("chat", "a".into()), ("window", Data::Integer(1))]);
    ws.send(SHELL, SHELL, Data::map([("open", open)]));
    fine(&ws);
    asked(&mut ws);
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    let Some(Data::Integer(seat)) = state.get("current").cloned() else {
        panic!("{state:?}")
    };
    let offer = format!("shell/agent-chat#talk-{seat}/skill-offer#skill-offer-{seat}");

    let look = Data::map([("look", true.into())]);
    for turn in 1..3 {
        chat(&mut ws, "idle", turn);
        assert_eq!(asked(&mut ws), [(format!("{offer}-{turn}"), look.clone())]);
        chat(&mut ws, "working", turn + 1);
        assert!(asked(&mut ws).is_empty());
    }

    // Once offered it stays, also as the next turn runs.
    publish(&mut ws, skill("missing", "missing", true));
    let view = ws.slot(&offer).unwrap().view().unwrap();
    assert!(format!("{view:?}").contains("Build plugins from Claude Code and Codex too?"));
    let both = Data::List(vec!["claude".into(), "agents".into()]);
    let Node::Stack(card) = view else {
        panic!("{view:?}")
    };
    let install = card.children.iter().find_map(|child| match child {
        Node::Button(button) if button.label == "Install" => button.action.clone(),
        _ => None,
    });
    ws.dispatch(&offer, &install.unwrap());
    let heard = asked(&mut ws);
    assert_eq!(heard.last().unwrap().1, Data::map([("install", both)]));
}

/// Every Luau example of the skill is a mod that loads and draws.
#[test]
fn what_the_skill_teaches_works() {
    let guide = include_str!(
        "../../../../apps/simple/providers/agent_skill/simple-plugins/reference/luau.md"
    );
    let examples: Vec<&str> = guide
        .split("```lua\n")
        .skip(1)
        .filter_map(|rest| rest.split("```").next())
        .filter(|code| code.contains("return mod"))
        .collect();
    assert!(!examples.is_empty());
    let dir = tempfile::tempdir().unwrap();
    for (index, code) in examples.iter().enumerate() {
        write(dir.path(), &format!("mods/taught-{index}/main.luau"), code);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let layers = [
        root.join("app"),
        root.join("examples/projects"),
        root.join("apps/simple"),
        dir.path().to_owned(),
    ];
    let ws = Workspace::open(crate::Roots::new(layers), false);
    fine(&ws);
    for index in 0..examples.len() {
        assert!(!lines(&ws, &format!("taught-{index}")).is_empty());
    }
}

/// What a new chat's agent is told, in an app checked by `check`.
fn brief(check: &str) -> String {
    let (_dir, mut ws) = simple(&[]);
    publish(&mut ws, skill("missing", "missing", false));
    let layer = Data::map([("role", "app".into()), ("path", "/app".into())]);
    let target = Data::map([("check", check.into()), ("layers", Data::List(vec![layer]))]);
    ws.set_host("acp", Data::map([("target", target)]));
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("agents", Data::List(vec!["claude".into()])),
        ("cwd", "/mods".into()),
        ("chats", Data::List(vec![])),
    ]);
    ws.set_host("chat", service);
    fine(&ws);
    ws.take_outbox();
    let send = Data::map([("msg", "send".into()), ("value", "A plugin".into())]);
    ws.send(TALK, TALK, send);
    fine(&ws);
    let start = ws.take_outbox().into_iter().find_map(|(to, _, msg)| {
        (to == "chat" && msg.get("start").is_some()).then(|| msg.get("context").cloned())
    });
    let Some(Some(Data::String(brief))) = start else {
        panic!("no brief: {start:?}")
    };
    brief.to_string()
}

#[test]
fn its_own_agent_is_told_where_the_skill_and_the_command_are() {
    let told = brief("\"/Apps/Simple\" --profile simple --check");
    assert!(told.contains("/app/providers/agent_skill/simple-plugins/SKILL.md"));
    assert!(told.contains("run `\"/Apps/Simple\" --profile simple`."));
    assert!(told.contains("# Checking") && !told.contains("{plugins}"));
    // Where no such command is known, a plugin could not be linked.
    assert!(!brief("just check").contains("# Plugins"));
}
