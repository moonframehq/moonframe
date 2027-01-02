//! From a local prompt or the example gallery to the context sent to a new agent.
mod cost;

use {
    super::*,
    crate::{
        AppLayer, Roots, SHELL,
        view_access::{Acting, ViewAct},
    },
};

const TALK: &str = "shell/agent-chat#talk-1";
const APPS: &str = "shell/apps-page#apps";
const IDEAS: &str = "shell/apps-page#apps/recipe-picker#ideas";
const PANEL: &str = "shell/app-chat#app-chat";
const PANEL_TALK: &str = "shell/app-chat#app-chat/agent-chat#talk-app-in-activity";
const GUIDE: &str = "# Related app layouts";

fn simple() -> (tempfile::TempDir, Workspace) {
    simple_at(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

fn simple_at(root: &Path) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open_for_window(
        profile(root, user.path()),
        false,
        Some(Box::<Memory>::default()),
        Default::default(),
    );
    connect(&mut ws);
    (user, ws)
}

/// An app of the activity bar that is no chat's window, so its panel
/// starts a chat of its own.
fn write_activity(user: &Path) {
    let source = "return mod { region = 'activity', view = function() return ui.text 'here' end }";
    write(user, "mods/in-activity/main.luau", source);
}

fn simple_with_activity() -> (tempfile::TempDir, Workspace) {
    let (user, mut ws) = simple();
    write_activity(user.path());
    ws.reload();
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (user, ws)
}

fn show_activity(ws: &mut Workspace) {
    let show = Data::map([("activity", "in-activity".into())]);
    ws.send(SHELL, SHELL, show);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn open_panel(ws: &mut Workspace) {
    ws.send(SHELL, PANEL, "side".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn profile(root: &Path, user: &Path) -> Roots {
    let packages = simple_manifest::packages(root, None).unwrap();
    let mut roots = Roots::profile(
        root.join("app"),
        packages.iter().cloned(),
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: vec![],
        }),
        None,
        user.to_owned(),
    );
    for path in packages {
        roots = roots.trusting(&path);
    }
    roots
}

fn connect(ws: &mut Workspace) {
    // The bundled provider is present even when the library stays closed.
    ws.set_host("agent_skill", Data::map([("available", true.into())]));
    let layers = ["app", "toolbox"]
        .map(|role| Data::map([("role", role.into()), ("path", format!("/{role}").into())]));
    ws.set_host(
        "acp",
        Data::map([("target", Data::map([("layers", Data::List(layers.into()))]))]),
    );
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("default", "claude".into()),
            ("agents", Data::List(vec!["claude".into()])),
            ("cwd", "/mods".into()),
            ("chats", Data::List(vec![])),
            ("examples", Data::map([("list", Data::List(vec![]))])),
            (
                "hosts",
                Data::List(vec![Data::map([
                    ("id", "studio".into()),
                    ("name", "Studio".into()),
                    ("state", "ready".into()),
                    ("agents", Data::List(vec!["claude".into()])),
                ])]),
            ),
        ]),
    );
    ws.take_outbox();
}

fn send(ws: &mut Workspace, prompt: &str) -> String {
    ws.send(
        TALK,
        TALK,
        Data::map([("msg", "send".into()), ("value", prompt.into())]),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let (_, _, msg) = ws
        .take_outbox()
        .into_iter()
        .find(|(_, _, msg)| msg.get("start").is_some())
        .unwrap();
    let Some(Data::String(text)) = msg.get("context") else {
        panic!("expected a brief")
    };
    text.to_string()
}

#[test]
fn the_local_brief_adds_only_relevant_layouts_without_copying_the_prompt() {
    let (_user, mut ws) = simple();
    let text = send(&mut ws, "Build a Kanban task board for customer-717.");
    assert!(text.contains("/app/components/<name>.luau"));
    assert!(text.contains("/app/templates/"));
    assert!(text.contains("app:plugins") && text.contains("not_loaded"));
    assert!(text.contains("/toolbox/components/<name>.luau"));
    let (_, guide) = text.split_once(GUIDE).expect("layout suggestions");
    assert!(guide.contains("record-views"), "{guide}");
    assert!(guide.contains("tasks.luau"), "{guide}");
    assert!(!guide.contains("customer-717"));
    assert!(!guide.contains("account-mail"));
}

#[test]
fn a_new_chat_gets_the_matching_window_or_optional_tool() {
    for (prompt, expected) in [
        ("A relational database of linked records", "record-database"),
        ("Chart my SQLite database", "bundled/data-sources"),
        ("Build a KPI dashboard", "data-dashboard"),
        ("Build me a Git history viewer", "git-workspace"),
        ("Split my terminal tabs", "terminal-workspace"),
        ("Give me a code workbench", "project-workspace"),
        ("Organize parallel coding agents", "bundled/agent-desk"),
        ("Make a weekly planner", "bundled/planner"),
        ("Give me a writing desk", "bundled/documents"),
        ("Read two inboxes in an email client", "mail-workspace"),
        ("Make a wiki with backlinks", "knowledge-base"),
        ("Open my Commonplace vault", "bundled/commonplace"),
        ("Build a team chat with reactions", "messaging-workspace"),
        (
            "A direct messaging app with contacts",
            "messaging-workspace",
        ),
        ("Put my saved places on a map", "map-explorer"),
        ("Browse albums and make a playlist", "media-library"),
        ("Browse my movie library by genre", "media-library"),
        ("Make a multitrack video editor", "bundled/video-studio"),
        ("I need a microphone recorder", "bundled/audio-studio"),
        ("Show live scopes and dropped frames", "live-instruments"),
        ("Run the film scanner", "bundled/live-instruments"),
        ("Search installed apps with a hotkey", "bundled/launcher"),
        ("Give me a torrent client", "bundled/downloads"),
        ("Organize my saved windows", "bundled/window-manager"),
        ("Make a desktop with tiling windows", "desktop.luau"),
        ("Build a shelf with a receiver chooser", "shelf.luau"),
        ("Make a live property inspector", "inspector.luau"),
    ] {
        let (_user, mut ws) = simple();
        let text = send(&mut ws, prompt);
        let (_, guide) = text.split_once(GUIDE).unwrap_or_else(|| panic!("{prompt}"));
        assert!(guide.contains(expected), "{prompt}: {guide}");
        if expected.starts_with("bundled/") {
            assert!(guide.contains("app:plugins") && guide.contains("refusals"));
        }
    }
}

#[test]
fn an_agent_can_reopen_a_listed_activity_but_cannot_open_an_unknown_id() {
    for plugin in [
        "audio-studio",
        "commonplace",
        "downloads",
        "launcher",
        "live-instruments",
        "planner",
        "video-studio",
        "window-manager",
    ] {
        let (_user, mut ws) = plugin_packages::simple(plugin);
        ws.set_host("chat", Data::map([("chats", Data::List(vec![]))]));
        ws.take_outbox();
        let show = |ws: &mut Workspace, id| {
            let (to, msg) = ws
                .agent_command(SHELL, "show_app", Some(id), false)
                .unwrap();
            ws.send(&to, &to, msg);
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
            let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
            state.get("app").cloned()
        };
        assert!(show(&mut ws, "missing").is_none());
        assert_eq!(show(&mut ws, plugin), Some(plugin.into()));
        assert_eq!(show(&mut ws, "another"), Some(plugin.into()));
        for (to, from, msg) in ws.take_outbox() {
            if to == "chat" {
                assert!(msg.get("start").is_none(), "{from}: {msg:?}");
            }
        }
    }
}

#[test]
fn ordinary_questions_and_remote_chats_skip_the_local_catalogue() {
    let (_user, mut ws) = simple();
    assert!(!send(&mut ws, "What is the capital of France?").contains(GUIDE));
    let (_user, mut ws) = simple();
    ws.send(TALK, TALK, Data::map([("machine", "studio".into())]));
    let text = send(&mut ws, "Build me a Kanban task board");
    assert!(!text.contains(GUIDE));
    assert!(!text.contains("/toolbox/components/"));
}

fn press(ws: &mut Workspace, name: &str, label: &str) {
    let tree = ws.view_tree(name, &|_| true, &|_, _| None).unwrap();
    let node = tree
        .nodes
        .iter()
        .find(|n| n.name.contains(label))
        .unwrap_or_else(|| panic!("{label} missing from {}", tree.lines()));
    let Acting::Send { owner, action } = ws
        .view_act(name, &|_| true, &node.reference, &ViewAct::Click)
        .unwrap()
    else {
        panic!("expected click")
    };
    ws.dispatch(&owner, &action);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn views_load_what_they_defer_only_once_shown() {
    let (_user, mut ws) = simple_with_activity();
    let loaded = |ws: &Workspace, owner: &str, component: &str| {
        ws.slot(owner)
            .unwrap()
            .loaded_components()
            .unwrap()
            .iter()
            .any(|name| name == component)
    };
    assert!(!loaded(&ws, SHELL, "apps-page"));
    assert!(!loaded(&ws, PANEL, "simple-chat"));
    assert!(!loaded(&ws, TALK, "app-recipes"));
    ws.send(SHELL, SHELL, "apps".into());
    assert!(loaded(&ws, SHELL, "apps-page"));
    assert!(!loaded(&ws, APPS, "app-recipes"));
    press(&mut ws, APPS, "Start a new app");
    assert!(loaded(&ws, IDEAS, "app-recipes"));
    assert!(!loaded(&ws, APPS, "app-recipes"));
    assert!(!loaded(&ws, SHELL, "app-recipes"));

    show_activity(&mut ws);
    assert!(!loaded(&ws, PANEL, "simple-chat"));
    open_panel(&mut ws);
    assert!(loaded(&ws, PANEL, "simple-chat"));
}

#[test]
fn a_recipe_is_an_editable_suggestion_not_an_automatic_send() {
    let (_user, mut ws) = simple();
    ws.send(SHELL, SHELL, "apps".into());
    press(&mut ws, APPS, "Start a new app");
    ws.send(
        IDEAS,
        IDEAS,
        Data::map([("msg", "query".into()), ("value", "kanban".into())]),
    );
    press(&mut ws, IDEAS, "Use Project board prompt");
    let state = ws.slot(TALK).unwrap().state().unwrap().unwrap();
    let Some(Data::String(draft)) = state.get("draft") else {
        panic!("no draft")
    };
    assert!(draft.contains("Kanban"), "{draft}");
    assert!(
        ws.take_outbox()
            .iter()
            .all(|(_, _, msg)| msg.get("start").is_none() && msg.get("prompt").is_none())
    );
    let text = send(&mut ws, "What is the capital of France?");
    assert!(!text.contains(GUIDE));
}

#[test]
fn scrolling_loads_more_ideas_and_searching_resets_while_preserving_draft() {
    let (_user, mut ws) = simple();
    let draft = "Leave my unfinished question here";
    ws.send(
        TALK,
        TALK,
        Data::map([("msg", "draft".into()), ("value", draft.into())]),
    );
    ws.send(SHELL, SHELL, "apps".into());
    press(&mut ws, APPS, "Start a new app");
    let shown = |ws: &Workspace| {
        ws.view_tree(IDEAS, &|_| true, &|_, _| None)
            .unwrap()
            .lines()
    };
    let initial = shown(&ws);
    assert!(initial.contains("Use Project board prompt"));
    assert!(!initial.contains("Use Support desk prompt"));
    ws.send(IDEAS, IDEAS, "more".into());
    let after_scroll = shown(&ws);
    assert!(after_scroll.contains("Use Project board prompt"));
    assert!(after_scroll.contains("Use Support desk prompt"));
    ws.send(
        IDEAS,
        IDEAS,
        Data::map([("msg", "query".into()), ("value", "xyzzyxyzzy".into())]),
    );
    assert!(shown(&ws).contains("No matching ideas"));
    ws.send(IDEAS, IDEAS, "clear".into());
    let reset = shown(&ws);
    assert!(reset.contains("Use Project board prompt"));
    assert!(!reset.contains("Use Support desk prompt"));
    press(&mut ws, IDEAS, "Use Project board prompt");
    let state = ws.slot(TALK).unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("draft"), Some(&draft.into()));
    assert_eq!(
        state.get("offer").and_then(|offer| offer.get("by")),
        Some(&"App ideas".into())
    );
}

/// Compare two source trees with one build, including the first recipe lookup
/// in an unprimed agent-chat. Only the Send event is timed, never file reads.
/// SIMPLE_BEFORE=/path/to/baseline cargo test -p moonframe-core --release --lib first_prompt_cost -- --ignored --nocapture
#[test]
#[ignore = "a timing, run by hand"]
fn first_prompt_cost() {
    let mut roots = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")];
    if let Some(before) = std::env::var_os("SIMPLE_BEFORE") {
        roots.insert(0, before.into());
    }
    let mut samples = vec![Vec::new(); roots.len()];
    for round in 0..33 {
        for (root, times) in roots.iter().zip(&mut samples) {
            let (_user, mut ws) = simple_at(root);
            let start = std::time::Instant::now();
            let _brief = send(&mut ws, "Build a sales CRM with a Kanban board and a table");
            let took = start.elapsed();
            if round >= 2 {
                times.push(took);
            }
        }
    }
    for (root, mut times) in roots.iter().zip(samples) {
        times.sort();
        eprintln!(
            "{}: median {:?}, p95 {:?}",
            root.display(),
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
    }
}
