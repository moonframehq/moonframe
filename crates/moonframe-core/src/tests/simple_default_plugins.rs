//! Simple's default-on plugins: their window-only briefs, and Simple running
//! cleanly when all of them are turned off.

use {
    super::{simple_plugins::sized, *},
    crate::{AppLayer, MenuEntry, Request, Roots, SHELL},
};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn open_simple(plugins: &[&str]) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let root = repo();
    let mut packages = vec![root.join("examples/projects")];
    let plugin_paths: Vec<PathBuf> = plugins
        .iter()
        .map(|name| root.join("examples/plugins").join(name))
        .collect();
    packages.extend(plugin_paths.iter().cloned());
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let mut roots = Roots::profile(
        root.join("app"),
        packages,
        Some(app),
        None,
        dir.path().to_owned(),
    );
    for path in &plugin_paths {
        roots = roots.trusting(path);
    }
    let mut ws = Workspace::open(roots, false);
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
    let one = |id: &str, title: &str, extra: Option<(&str, &str)>| {
        let mut fields = vec![
            ("id", Data::from(id)),
            ("title", Data::from(title)),
            ("kind", Data::from("Example")),
            ("icon", Data::from("sparkles")),
            ("reply", Data::from("Done.")),
            ("unread", Data::from(true)),
            ("following", Data::from("offers")),
        ];
        if let Some((key, value)) = extra {
            fields.push((key, Data::from(value)));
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
                    Data::List(vec![
                        one(
                            "trip",
                            "Plan a weekend in Big Sur",
                            Some(("needs", "trip-map")),
                        ),
                        one(
                            "own-chats",
                            "Find any chat you had",
                            Some(("mod", "own-chats")),
                        ),
                        one("offers", "Compare two job offers", None),
                    ]),
                ),
            ]),
        ),
    ])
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

    let apply = |ws: &mut Workspace| {
        for (from, request) in ws.take_requests() {
            if let Request::Brief(brief) = request {
                ws.brief(&from, brief).unwrap();
            }
        }
    };
    apply(&mut ws);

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
        apply(&mut ws);
        assert!(ws.briefs().is_empty(), "{:?}", ws.briefs());
        let window_briefs = ws.window_briefs();
        let (_, text) = window_briefs
            .iter()
            .find(|(name, _)| name == mod_name)
            .unwrap_or_else(|| panic!("missing on brief for {mod_name}"));
        assert!(text.contains(on_needle), "{mod_name}: {text}");

        ws.set_host(provider, Data::map([("available", false.into())]));
        apply(&mut ws);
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

/// Turning off all 11 extracted plugins leaves Simple working cleanly:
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
    let talk = format!(
        "{:?}",
        ws.slot("shell/agent-chat#talk-1").unwrap().view().unwrap()
    );
    assert!(talk.contains("See 1 examples"), "{talk}");
    ws.send(SHELL, SHELL, "examples".into());
    let history = format!(
        "{:?}",
        ws.slot("shell/chat-history#list").unwrap().view().unwrap()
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
    let talk = format!(
        "{:?}",
        ws.slot("shell/agent-chat#talk-1").unwrap().view().unwrap()
    );
    assert!(talk.contains("See 3 examples"), "{talk}");
    ws.send(SHELL, SHELL, "examples".into());
    let history = format!(
        "{:?}",
        ws.slot("shell/chat-history#list").unwrap().view().unwrap()
    );
    assert!(history.contains("Compare two job offers"), "{history}");
    assert!(history.contains("Plan a weekend in Big Sur"), "{history}");
    assert!(history.contains("Find any chat you had"), "{history}");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
