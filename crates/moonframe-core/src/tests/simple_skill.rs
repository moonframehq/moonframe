//! The skill for agents outside Simple: its row and dialog in Settings
//! (`components/skill-setting`), the card in a chat (`components/skill-offer`)
//! and what the chat's own agent is told of it. The provider decides
//! (crates/moonframe-agent-skill).
use {
    super::{simple_plugins::simple, *},
    crate::{Platform, SHELL, WindowState},
};

const PAGE: &str = "settings-plugins";
const SETTING: &str = "settings-plugins/skill-setting#skill";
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
fn a_chat_shows_one_card_and_only_when_offered() {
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
    let talk = format!("shell/agent-chat#talk-{seat}");
    let offer = format!("{talk}/skill-offer#skill-offer-{seat}");
    const ASK: &str = "Build plugins from Claude Code and Codex too?";
    for turn in 1..3 {
        chat(&mut ws, "idle", turn);
        // A turn asks nothing, and mounts nothing whose state would be kept.
        assert!(asked(&mut ws).is_empty());
        assert!(ws.slot(&offer).is_none());
    }

    publish(&mut ws, skill("missing", "missing", true));
    assert!(lines(&ws, &offer).contains(ASK));
    chat(&mut ws, "working", 3);
    // The same one as the next turn runs.
    assert!(lines(&ws, &offer).contains(ASK));
    let both = Data::List(vec!["claude".into(), "agents".into()]);
    let view = ws.slot(&offer).unwrap().view().unwrap();
    let mut buttons = messaging::buttons(view).into_iter();
    let install = buttons.find(|button| button.label == "Install").unwrap();
    let install = install.action.clone().unwrap();
    ws.dispatch(&offer, &install);
    assert_eq!(asked(&mut ws), [(
        offer.clone(),
        Data::map([("install", both)])
    )]);

    publish(&mut ws, skill("installed", "installed", false));
    assert!(ws.slot(&offer).is_none());
}

/// The skill changed since the user edited the copy Claude Code reads.
fn behind() -> Data {
    let place = Data::map([
        ("id", "claude".into()),
        ("name", "Claude Code".into()),
        ("path", "~/.claude/skills/simple-plugins".into()),
        ("state", "yours".into()),
        ("changed", true.into()),
    ]);
    let other = Data::map([
        ("id", "agents".into()),
        ("name", "Codex and others".into()),
        ("path", "~/.agents/skills/simple-plugins".into()),
        ("state", "installed".into()),
    ]);
    Data::map([
        ("available", true.into()),
        ("update", true.into()),
        ("places", Data::List(vec![place, other])),
    ])
}

#[test]
fn an_update_of_an_edited_copy_is_the_users_to_take() {
    let (_dir, mut ws) = page(Platform::Macos);
    publish(&mut ws, behind());
    let shown = lines(&ws, PAGE);
    assert!(shown.contains("changed since you edited"), "{shown}");
    assert!(shown.contains("Update…"));

    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "mods/card/main.luau",
        "local offer = use \"skill-offer\"
         return mod { view = function(_, app) return offer { id = \"o\", skill = app.agent_skill } end }",
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let layers = [
        root.join("app"),
        root.join("examples/projects"),
        root.join("apps/simple"),
        user.path().to_owned(),
    ];
    let mut ws = Workspace::open(crate::Roots::new(layers), false);
    publish(&mut ws, behind());
    let card = "card/skill-offer#o";
    ws.take_outbox();
    for (label, msg) in [
        (
            "Replace",
            Data::map([("replace", Data::List(vec!["claude".into()]))]),
        ),
        ("Keep mine", Data::map([("keep", true.into())])),
    ] {
        let view = ws.slot(card).unwrap().view().unwrap();
        let mut buttons = messaging::buttons(view).into_iter();
        let button = buttons.find(|button| button.label == label).unwrap();
        let action = button.action.clone().unwrap();
        ws.dispatch(card, &action);
        assert_eq!(asked(&mut ws).pop().unwrap().1, msg);
    }
}

#[test]
fn wasm_guide_keeps_cargo_builds_outside_plain_plugin_folders() {
    let guide = include_str!(
        "../../../../apps/simple/providers/agent_skill/simple-plugins/reference/wasm.md"
    );
    let mut builds = 0;
    for script in guide
        .split("```sh\n")
        .skip(1)
        .filter_map(|block| block.split("```").next())
    {
        let mut external = false;
        for line in script.lines() {
            if line == "out=$(mktemp -d)" {
                external = true;
            }
            if line.starts_with("cargo build ") || line.starts_with("cargo test ") {
                assert!(external && line.contains("--target-dir \"$out\""), "{line}");
                builds += 1;
            }
        }
    }
    assert!(builds > 0);
    assert!(guide.contains("cp \"$out/wasm32-wasip2/release/next_train.wasm\" provider.wasm"));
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

/// What a new chat's agent is told, in an app whose command line is `command`.
fn brief(command: Option<&str>) -> String {
    let (_dir, mut ws) = simple(&[]);
    publish(&mut ws, skill("missing", "missing", false));
    let layer = Data::map([("role", "app".into()), ("path", "/app".into())]);
    let target = Data::map([
        ("check", "simple --check /app".into()),
        ("command", command.map_or(Data::Nil, Into::into)),
        ("layers", Data::List(vec![layer])),
    ]);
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
    let told = brief(Some("\"/Apps/Simple\" --profile simple"));
    assert!(told.contains("/app/providers/agent_skill/simple-plugins/SKILL.md"));
    assert!(told.contains("run `\"/Apps/Simple\" --profile simple`."));
    assert!(told.contains("# Checking") && !told.contains("{plugins}"));
    // Where no such command is known, a plugin could not be linked.
    assert!(!brief(None).contains("# Plugins"));
}

#[test]
fn the_skill_documents_cloning_moonframe_and_both_tracks() {
    let skill =
        include_str!("../../../../apps/simple/providers/agent_skill/simple-plugins/SKILL.md");
    let publish = include_str!(
        "../../../../apps/simple/providers/agent_skill/simple-plugins/reference/publish.md"
    );
    let dev = include_str!(
        "../../../../apps/simple/providers/agent_skill/simple-plugins/reference/simple-dev.md"
    );
    for folder in ["~/code/moonframe", "~/dev", "~/src", "~/Projects", "~/work"] {
        assert!(skill.contains(folder), "SKILL.md missing {folder}");
        assert!(dev.contains(folder), "simple-dev.md missing {folder}");
    }
    assert!(skill.contains("reference/publish.md"));
    assert!(skill.contains("reference/simple-dev.md"));
    assert!(publish.contains("~/code/moonframe"));
    assert!(publish.contains("website/site/plugins.json"));
    assert!(publish.contains("simple-dev.md"));
    for snippet in [
        "https://github.com/moonframehq/moonframe",
        "just app simple",
        "just types",
        "just check-file-size",
        "just check-sorted",
        "just ci",
        "just screenshot",
        "just component-shot",
    ] {
        assert!(dev.contains(snippet), "simple-dev.md missing {snippet}");
    }
}

fn tree_brief(folder: &str, with_skill: bool) -> String {
    let (_dir, mut ws) = simple(&[]);
    if with_skill {
        publish(&mut ws, skill("missing", "missing", false));
        let layer = Data::map([("role", "app".into()), ("path", "/app".into())]);
        let target = Data::map([
            ("check", "simple --check /app".into()),
            ("command", "\"/Apps/Simple\" --profile simple".into()),
            ("layers", Data::List(vec![layer])),
        ]);
        ws.set_host("acp", Data::map([("target", target)]));
    }
    let tree = |path: &str, branch: &str, primary: bool| {
        Data::map([
            ("path", path.into()),
            ("branch", branch.into()),
            ("primary", primary.into()),
        ])
    };
    let project = |path: &str, branch: &str, trees: Vec<Data>| {
        Data::map([
            ("path", path.into()),
            ("branch", branch.into()),
            ("worktrees", Data::List(trees)),
        ])
    };
    let moonframe_trees = vec![
        tree("/code/moonframe", "main", true),
        tree("/code/moonframe/trees/fix", "fix", false),
    ];
    let projects = Data::map([
        ("available", true.into()),
        (
            "projects",
            Data::List(vec![
                project("/code/moonframe/trees/fix", "fix", moonframe_trees.clone()),
                project("/code/moonframe", "main", moonframe_trees),
                project("/code/other", "main", vec![tree(
                    "/code/other",
                    "main",
                    true,
                )]),
            ]),
        ),
    ]);
    ws.set_host("projects", projects);
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("agents", Data::List(vec!["claude".into()])),
        ("cwd", "/mods".into()),
        ("chats", Data::List(vec![])),
    ]);
    ws.set_host("chat", service);
    let ask = Data::map([
        ("n", Data::Integer(1)),
        ("new", true.into()),
        ("folder", folder.into()),
    ]);
    ws.send(SHELL, "topic:simple/open", ask);
    fine(&ws);
    ws.take_outbox();
    let send = Data::map([("msg", "send".into()), ("value", "Help".into())]);
    ws.send(TALK, TALK, send);
    fine(&ws);
    let start = ws.take_outbox().into_iter().find_map(|(to, _, msg)| {
        (to == "chat" && msg.get("start").is_some()).then(|| msg.get("context").cloned())
    });
    let Some(Some(Data::String(brief))) = start else {
        panic!("no brief for {folder}: {start:?}")
    };
    brief.to_string()
}

#[test]
fn a_worktree_chat_is_told_where_the_skill_and_dev_guide_are() {
    let mf = tree_brief("/code/moonframe/trees/fix", true);
    assert!(
        mf.contains("/app/providers/agent_skill/simple-plugins/SKILL.md"),
        "{mf}"
    );
    assert!(
        mf.contains("/app/providers/agent_skill/simple-plugins/reference/simple-dev.md"),
        "{mf}"
    );
    assert!(
        mf.contains("run `\"/Apps/Simple\" --profile simple`."),
        "{mf}"
    );

    let other = tree_brief("/code/other", true);
    assert!(
        other.contains("/app/providers/agent_skill/simple-plugins/SKILL.md"),
        "{other}"
    );
    assert!(!other.contains("simple-dev.md"), "{other}");

    // Even without `agent_skill` published, a moonframe worktree points at its own skill.
    let fallback = tree_brief("/code/moonframe/trees/fix", false);
    assert!(
        fallback.contains(
            "/code/moonframe/trees/fix/apps/simple/providers/agent_skill/simple-plugins/SKILL.md"
        ),
        "{fallback}"
    );
    assert!(fallback.contains("reference/simple-dev.md"), "{fallback}");
}
