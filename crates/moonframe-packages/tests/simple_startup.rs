//! Exercise Simple's actual profile, including default plugins and on_mount.

use {
    moonframe_core::{
        Acting, DEVTOOLS, DEVTOOLS_ACTIVITY, Data, Devtools, Platform, Request, ViewAct,
        WindowState, Workspace,
    },
    moonframe_packages::{packages, paths::Folders},
    std::{fs, path::Path},
};

#[test]
fn simple_keeps_hidden_views_out_of_startup() -> Result<(), Box<dyn std::error::Error>> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let user = tempfile::tempdir()?;
    let folders = Folders {
        builtin: repo.join("app"),
        host: None,
        user: Some(user.path().to_owned()),
        profile: Some("simple".into()),
        bundled: None,
    };
    let profile = folders.own().ok_or("missing profile")?;
    let app = repo.join("apps/simple");
    let manifest = packages::App::read(&app)?.ok_or("missing Simple manifest")?;
    let requires = manifest.requires.iter().map(|path| app.join(path));
    for folder in requires.chain([app.clone()]) {
        let path = folder.to_str().ok_or("invalid path")?;
        packages::link(&profile, path, &|_| Ok(()))?;
    }
    let window = profile.join("mods/window-1");
    fs::create_dir_all(&window)?;
    fs::write(
        window.join("main.luau"),
        r#"local git = use "git-workspace"
        return mod { view = function() return git { id = "review", path = "/code/project" } end }"#,
    )?;
    let mut ws = Workspace::open_for_window(folders.roots(), false, None, Default::default());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    for name in [DEVTOOLS_ACTIVITY, "git-workspace"] {
        assert!(ws.slot(name).ok_or(name)?.state().is_none(), "{name}");
    }
    // The mods still run to offer their briefs, listen to topics and handle
    // commands. Only their mounted views need these components.
    for (name, component) in [
        ("disk-map", "breadcrumbs"),
        ("folder-browser", "folder-contents"),
        ("memories", "memories"),
        ("own-chats", "chats-window"),
        ("project-editor", "file-tree"),
        ("settings-chats", "dropdown"),
        ("settings-connections", "account-row"),
        ("settings-environment", "given-to-field"),
        ("settings-security", "given-to-field"),
    ] {
        let loaded = ws.slot(name).ok_or(name)?.loaded_components()?;
        assert!(!loaded.iter().any(|s| s == component), "{name}: {loaded:?}");
    }

    ws.send(
        DEVTOOLS,
        DEVTOOLS,
        Data::map([("select_tab", "activity".into())]),
    );
    assert!(ws.take_requests().iter().any(|(from, request)| {
        from == DEVTOOLS_ACTIVITY
            && matches!(request, Request::Devtools(Devtools::Activity { action, .. }) if action == "snapshot")
    }));
    ws.prepare_mod_window("window-1").ok_or("window")?;
    assert!(ws.take_outbox().iter().any(|(to, from, msg)| {
        to == "projects"
            && from.starts_with("git-workspace#")
            && msg.get("git") == Some(&"status".into())
    }));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    macos_chat_settings(&mut ws)
}

/// Exercise the macOS-only shortcut controls on every CI host.
fn macos_chat_settings(ws: &mut Workspace) -> Result<(), Box<dyn std::error::Error>> {
    ws.set_window(WindowState {
        platform: Platform::Macos,
        ..WindowState::default()
    });
    let loaded = ws
        .slot("settings-chats")
        .ok_or("settings-chats")?
        .loaded_components()?;
    for control in ["dropdown", "shortcut-field", "settings-row"] {
        assert!(!loaded.iter().any(|name| name == control), "{loaded:?}");
    }
    let page = ws.view_tree("settings-chats", &|_| true, &|_, _| None)?;
    let lines = page.lines();
    assert!(lines.contains("New chat shortcut"), "{lines}");
    assert!(lines.contains("Show in menu bar"), "{lines}");
    let shortcut = page
        .nodes
        .iter()
        .find(|node| node.name == "New chat shortcut: not set")
        .ok_or("missing shortcut control")?;
    let Acting::Send { owner, action } = ws.view_act(
        "settings-chats",
        &|_| true,
        &shortcut.reference,
        &ViewAct::Click,
    )?
    else {
        panic!("expected the shortcut control to start recording");
    };
    ws.dispatch(&owner, &action);
    let recording = ws
        .view_tree("settings-chats", &|_| true, &|_, _| None)?
        .lines();
    assert!(recording.contains("Press keys"), "{recording}");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    Ok(())
}
