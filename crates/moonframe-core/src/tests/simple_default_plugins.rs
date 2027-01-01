//! Simple's default-on plugins: their window-only briefs, and Simple running
//! cleanly with individual plugins disabled or all of them turned off.

mod activity;

#[path = "../../tests/support/simple.rs"]
mod simple;

use {
    super::{
        plugin_packages::{data, host},
        simple_plugins::sized,
        *,
    },
    crate::{AppLayer, MenuEntry, Request, Roots, SHELL},
    serde_json::json,
};

const WELCOME: &str = "shell/agent-chat#talk-1/simple-welcome#welcome";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub(super) fn open_simple(plugins: &[&str]) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = simple::open(&repo(), dir.path(), plugins.iter().copied()).unwrap();
    assert!(ws.problems().is_empty(), "{plugins:?}: {:?}", ws.problems());
    sized(&mut ws, 1180, 760);
    (dir, ws)
}

fn agents_menu(ws: &Workspace) -> (bool, bool) {
    ws.menus()
        .iter()
        .flat_map(|menu| &menu.items)
        .find_map(|entry| match entry {
            MenuEntry::Item(item) if item.label == "Agents" => {
                Some((item.available, entry.listed()))
            },
            _ => None,
        })
        .expect("View -> Agents menu item")
}

fn sample_examples() -> Data {
    let one = |id: &str| {
        let path = repo()
            .join("apps/simple/examples")
            .join(id)
            .join("example.json");
        let about: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let mut fields = vec![
            ("id", Data::from(id)),
            ("unread", Data::from(true)),
            ("following", Data::from("offers")),
        ];
        for key in ["title", "kind", "icon", "reply", "needs", "mod"] {
            if let Some(value) = about[key].as_str() {
                fields.push((key, Data::from(value)));
            }
        }
        Data::map(fields)
    };
    Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("agents", Data::List(vec!["claude".into()])),
        ("chats", Data::List(vec![])),
        (
            "history",
            Data::map([
                ("revision", Data::Integer(1)),
                ("total", Data::Integer(0)),
                ("unread", Data::Integer(0)),
                ("folders", Data::List(vec![])),
            ]),
        ),
        (
            "examples",
            Data::map([
                ("hidden", false.into()),
                ("unread", Data::Integer(3)),
                (
                    "list",
                    Data::List(vec![one("trip"), one("own-chats"), one("offers")]),
                ),
            ]),
        ),
    ])
}

fn apply_briefs(ws: &mut Workspace) {
    for (from, request) in ws.take_requests() {
        if let Request::Brief(brief) = request {
            ws.brief(&from, brief).unwrap();
        }
    }
}

#[test]
fn each_default_plugin_can_be_switched_off_independently() {
    let defaults = simple::defaults(&repo()).unwrap();
    let names: Vec<_> = defaults.iter().map(String::as_str).collect();
    let active_briefs = |ws: &mut Workspace| {
        // Msgvault only sends a brief once its provider is available.
        ws.set_host("msgvault", Data::map([("available", true.into())]));
        apply_briefs(ws);
        ws.window_briefs()
    };
    let (_dir, mut all) = open_simple(&names);
    let briefs = active_briefs(&mut all);
    assert!(!briefs.is_empty());
    for &off in &names {
        let enabled: Vec<_> = names.iter().copied().filter(|name| *name != off).collect();
        let (_dir, mut ws) = open_simple(&enabled);
        let disabled = repo()
            .join("examples/plugins")
            .join(off)
            .canonicalize()
            .unwrap();
        let expected: Vec<_> = briefs
            .iter()
            .filter(|(name, _)| {
                all.package_of(name)
                    .and_then(|path| path.canonicalize().ok())
                    .as_deref()
                    != Some(disabled.as_path())
            })
            .cloned()
            .collect();
        assert_eq!(active_briefs(&mut ws), expected, "without {off}");
        assert_eq!(
            agents_menu(&ws),
            (off != "agents", off != "agents"),
            "without {off}"
        );

        ws.set_host("chat", sample_examples());
        ws.send(SHELL, SHELL, "examples".into());
        let gallery = format!(
            "{:?}",
            ws.slot("shell/apps-page#apps").unwrap().view().unwrap()
        );
        assert_eq!(
            gallery.contains("Plan a weekend in Big Sur"),
            off != "trip-map",
            "without {off}"
        );
        assert_eq!(
            gallery.contains("Find any chat you had"),
            off != "past-chats",
            "without {off}"
        );
        assert!(
            ws.problems().is_empty(),
            "without {off}: {:?}",
            ws.problems()
        );
    }
}

#[test]
fn only_bundled_memories_mounts_learning_and_offers_it_in_history() {
    let check = |ws: &mut Workspace, enabled: bool| {
        for dialog in ["shell/learn-chats#learn", "shell/learn-year#learn"] {
            assert_eq!(ws.slot(dialog).is_some(), enabled, "{dialog}");
        }
        // Even stale provider data must not activate a disabled plugin.
        let history = Data::map([("total", Data::Integer(1)), ("revision", Data::Integer(1))]);
        ws.set_host("chat", Data::map([("history", history)]));
        ws.set_host("memories", Data::map([("available", true.into())]));
        let agent = Data::map([("id", "claude".into()), ("name", "Claude Code".into())]);
        ws.set_host("past", Data::map([("apps", Data::List(vec![agent]))]));
        ws.send(SHELL, SHELL, "history".into());
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let history = format!(
            "{:?}",
            ws.slot("shell/chat-history#list").unwrap().view().unwrap()
        );
        assert_eq!(history.contains("Learn from my past chats"), enabled);
    };

    // Learning works even without Agents and Past Chats.
    let (_dir, mut ws) = open_simple(&["memories"]);
    assert!(
        ws.roots()
            .folders("providers", "provider.toml")
            .contains_key("past")
    );
    check(&mut ws, true);
    let (_dir, mut ws) = open_simple(&["past-chats"]);
    check(&mut ws, false);

    // A user-installed copy of the very same plugin is still not the app's.
    let (_dir, mut ws) = open_simple(&["memories"]);
    let plugin = repo().join("examples/plugins/memories");
    ws.set_roots(ws.roots().clone().granting(&plugin, Default::default()));
    assert!(ws.slot("memories").is_some());
    check(&mut ws, false);
}

fn with_subagent() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = open_simple(&[]);
    let agent =
        json!({"call_id": "c1", "label": "Check routes", "status": "running", "turn": "t1"});
    let chat = json!({
        "id": "a", "owner": SHELL, "cwd": "/mods/window-1", "status": "live",
        "view": {"status": "working", "title": "Trip", "subagents": [agent]}
    });
    host(
        &mut ws,
        "chat",
        json!({"available": true, "default": "claude", "chats": [chat]}),
    );
    ws.send(
        SHELL,
        SHELL,
        data(json!({"open": {"chat": "a", "window": 1}})),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

#[test]
fn subagent_details_open_and_close_without_plugins() {
    let (_dir, mut ws) = with_subagent();
    let pill = "shell/agent-chat#talk-1/subagents-pill#subagents-a";
    let panel = "shell/side-panel#side/subagents-panel#subagents-a";
    assert!(ws.slot(pill).is_some());
    ws.send(pill, pill, data(json!({"show": "c1"})));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(ws.slot(panel).is_some());
    let sent = ws.take_outbox();
    assert!(
        sent.iter()
            .any(|(to, _, msg)| to == "chat" && msg.get("open_subagent") == Some(&"c1".into()))
    );

    ws.send(panel, panel, data(json!({"close_details": true})));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let sent = ws.take_outbox();
    assert!(
        sent.iter()
            .any(|(to, _, msg)| to == "chat" && msg.get("close_subagent") == Some(&"c1".into()))
    );
    assert!(
        !sent
            .iter()
            .any(|(_, _, msg)| msg.get("stop_activity").is_some())
    );
    assert!(ws.slot(pill).is_some());
}

#[test]
fn progress_jobs_link_to_subagent_details_without_plugins() {
    let (_dir, mut ws) = with_subagent();
    let job = json!({"id":"j1", "owner":"c1", "at":1, "title":"Check routes", "line":"Searching",
            "steps":[{"state":"now", "text":"Compare routes"}]});
    let snapshot = json!({"window":"window-1", "now":2,
            "board":{"id":"plan", "title":"Trip", "jobs":[job]}});
    ws.send(
        "provider:boards",
        SHELL,
        data(json!({"progress_snapshot":snapshot})),
    );
    ws.send(
        SHELL,
        SHELL,
        data(json!({"subagents":"a", "window":1, "job":"j1"})),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let side = ws.slot("shell/side-panel#side").unwrap();
    assert!(format!("{:?}", side.view()).contains("Sub-agents"));
    let board = ws
        .slot("shell/side-panel#side/progress-board#expanded-plan")
        .unwrap();
    let view = format!("{:?}", board.view());
    assert!(view.contains("Compare routes"));
    assert!(view.contains("View sub-agent"));
}

/// Every extracted brief plugin marks its `app:brief` as `window = true`, so
/// worktree and quiet chats never receive window-building instructions, and
/// dynamic ones follow their provider's `available` flag.
#[test]
fn extracted_brief_plugins_emit_window_only_briefs() {
    let static_plugins = [
        ("disk-map", "disk-map", "disk-window"),
        ("feeds", "feeds", "feed-reader"),
        ("folder-browser", "folder-browser", "folder-window"),
        ("media", "media", "video"),
        ("past-chats", "own-chats", "chats-window"),
        ("project-editor", "project-editor", "project-window"),
        ("trip-map", "trip-map", "trip-map"),
    ];
    let dynamic_plugins = [
        (
            "calendars",
            "calendars",
            "calendars",
            "can't read their calendar",
            "calendar_events",
        ),
        (
            "location",
            "location",
            "location",
            "can't read their location",
            "user_location",
        ),
        ("msgvault", "msgvault", "msgvault", "", "mail_search"),
    ];
    let all_plugins: Vec<&str> = static_plugins
        .iter()
        .map(|(plugin, ..)| *plugin)
        .chain(dynamic_plugins.iter().map(|(plugin, ..)| *plugin))
        .collect();
    let (_dir, mut ws) = open_simple(&all_plugins);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());

    apply_briefs(&mut ws);

    // Every extracted brief is window-only, never in general chat briefs.
    assert!(ws.briefs().is_empty(), "{:?}", ws.briefs());
    let initial = ws.window_briefs();
    for (_, mod_name, needle) in static_plugins {
        let (_, text) = initial
            .iter()
            .find(|(name, _)| name == mod_name)
            .unwrap_or_else(|| panic!("missing initial window brief for {mod_name}"));
        assert!(text.contains(needle), "{mod_name}: {text}");
    }
    for (_, mod_name, _, off_needle, _) in dynamic_plugins {
        let found = initial.iter().find(|(name, _)| name == mod_name);
        if off_needle.is_empty() {
            assert!(
                found.is_none(),
                "{mod_name} should not emit a brief while unavailable"
            );
        } else {
            let (_, text) = found.unwrap_or_else(|| panic!("missing off brief for {mod_name}"));
            assert!(text.contains(off_needle), "{mod_name}: {text}");
        }
    }

    // Turning each dynamic provider on/off updates its window brief.
    for (_, mod_name, provider, off_needle, on_needle) in dynamic_plugins {
        ws.set_host(provider, Data::map([("available", true.into())]));
        apply_briefs(&mut ws);
        assert!(ws.briefs().is_empty(), "{:?}", ws.briefs());
        let window_briefs = ws.window_briefs();
        let (_, text) = window_briefs
            .iter()
            .find(|(name, _)| name == mod_name)
            .unwrap_or_else(|| panic!("missing on brief for {mod_name}"));
        assert!(text.contains(on_needle), "{mod_name}: {text}");

        ws.set_host(provider, Data::map([("available", false.into())]));
        apply_briefs(&mut ws);
        let window_briefs = ws.window_briefs();
        let found = window_briefs.iter().find(|(name, _)| name == mod_name);
        if off_needle.is_empty() {
            assert!(
                found.is_none(),
                "{mod_name} should clear brief when unavailable"
            );
        } else {
            let (_, text) = found.unwrap_or_else(|| panic!("missing off brief for {mod_name}"));
            assert!(text.contains(off_needle), "{mod_name}: {text}");
        }
    }
}

/// Turning off all default plugins leaves Simple working cleanly:
/// View -> Agents is hidden and ignored, and examples whose plugins are off
/// are filtered out of starters and the Examples gallery.
#[test]
fn simple_hides_missing_plugin_entries_and_examples() {
    let (_dir, mut ws) = open_simple(&[]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(agents_menu(&ws), (false, false));

    // Command palette omits Agents when its plugin is off.
    let search_agents = |ws: &mut Workspace| {
        ws.send(SHELL, SHELL, "palette".into());
        ws.send(
            SHELL,
            "shell/simple-palette#palette",
            Data::map([("msg", "query".into()), ("value", "agents".into())]),
        );
        let palette = format!(
            "{:?}",
            ws.slot("shell/simple-palette#palette")
                .unwrap()
                .view()
                .unwrap()
        );
        ws.send(SHELL, SHELL, "palette".into());
        palette
    };
    let palette = search_agents(&mut ws);
    assert!(!palette.contains("\"Agents\""), "{palette}");

    // Activating a missing plugin activity is a no-op.
    ws.take_requests();
    ws.send(SHELL, SHELL, Data::map([("activity", "agents".into())]));
    assert!(ws.take_requests().is_empty());
    assert_eq!(ws.shell().state().unwrap().unwrap().get("app"), None);

    // Only examples whose plugins are present appear in starters and Examples.
    ws.set_host("chat", sample_examples());
    let talk = format!("{:?}", ws.slot(WELCOME).unwrap().view().unwrap());
    assert!(talk.contains("Compare two job offers"), "{talk}");
    assert!(!talk.contains("Plan a weekend in Big Sur"), "{talk}");
    ws.send(SHELL, SHELL, "examples".into());
    let history = format!(
        "{:?}",
        ws.slot("shell/apps-page#apps").unwrap().view().unwrap()
    );
    assert!(history.contains("Compare two job offers"), "{history}");
    assert!(!history.contains("Plan a weekend in Big Sur"), "{history}");
    assert!(!history.contains("Find any chat you had"), "{history}");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());

    // With those plugins enabled, Agents and all three examples appear.
    let (_dir, mut ws) = open_simple(&["agents", "past-chats", "trip-map"]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(agents_menu(&ws), (true, true));
    let palette = search_agents(&mut ws);
    assert!(palette.contains("\"Agents\""), "{palette}");

    ws.set_host("chat", sample_examples());
    let talk = format!("{:?}", ws.slot(WELCOME).unwrap().view().unwrap());
    assert!(talk.contains("Plan a weekend in Big Sur"), "{talk}");
    assert!(talk.contains("Find any chat you had"), "{talk}");
    ws.send(SHELL, SHELL, "examples".into());
    let history = format!(
        "{:?}",
        ws.slot("shell/apps-page#apps").unwrap().view().unwrap()
    );
    assert!(history.contains("Compare two job offers"), "{history}");
    assert!(history.contains("Plan a weekend in Big Sur"), "{history}");
    assert!(history.contains("Find any chat you had"), "{history}");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn shell_reload_keeps_missing_mod_menus_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.luau");
    let source = |label: &str| {
        format!(
            r#"return mod {{
                menus = {{ {{ title = "View", items = {{
                    {{ label = "Agents", msg = "agents", mod = "agents" }},
                    {{ label = "{label}", msg = "always" }},
                }} }} }},
                view = function() return ui.text "{label}" end,
            }}"#
        )
    };
    fs::write(&main, source("One")).unwrap();
    let mut ws = Workspace::open(dir.path(), false);
    assert_eq!(agents_menu(&ws), (false, false));

    let loader = ws.shell_loader();
    fs::write(&main, source("Two")).unwrap();
    let prepared = loader.prepare(&main).unwrap();
    assert_eq!(ws.apply_shell_reload(prepared), crate::ShellReload::Applied);
    assert_eq!(agents_menu(&ws), (false, false));
}
