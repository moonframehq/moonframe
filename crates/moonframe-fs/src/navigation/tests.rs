#![allow(clippy::unwrap_used)]
use {
    crate::{
        Provider,
        dir::scan,
        ui_tests::{cabinet, messages},
    },
    moonframe_core::{Command, Data, Request, Workspace},
    moonframe_providers::to_json,
    serde_json::json,
    std::{fs, path::Path},
};

fn browser(path: &Path) -> (Provider, Workspace) {
    let mut provider = Provider {
        active: path.into(),
        home: path.into(),
        ..Provider::default()
    };
    provider.writers.insert("browser".into());
    provider.exchange.owner = Some("browser".into());
    let mut app = cabinet();
    messages(&mut app);
    publish(&mut provider, &mut app);
    (provider, app)
}

fn publish(provider: &mut Provider, app: &mut Workspace) {
    for path in provider.watched_paths() {
        let listing = scan(&path, || false).unwrap();
        provider.cache.store(path, Ok(listing));
    }
    app.set_host("fs", provider.snapshot());
    assert!(app.problems().is_empty(), "{:?}", app.problems());
}

fn dispatch(provider: &mut Provider, app: &mut Workspace, to: &str, msg: Data) {
    app.send(to, to, msg);
    for _ in 0..8 {
        let pending = messages(app);
        if pending.is_empty() {
            return;
        }
        for msg in pending {
            let request = to_json(&msg);
            provider.apply_message("browser", &request).unwrap();
        }
        publish(provider, app);
    }
    panic!("message loop");
}

fn field(app: &Workspace, name: &str) -> Data {
    app.slot("browser")
        .unwrap()
        .state_field(name)
        .unwrap_or_default()
}

#[test]
fn tabs_restore_history_selection_and_scroll_and_close_last_window() {
    let root = tempfile::tempdir().unwrap();
    let child = root.path().join("Folder");
    fs::create_dir(&child).unwrap();
    fs::write(child.join("record.txt"), "hello").unwrap();
    let (mut p, mut a) = browser(root.path());
    dispatch(&mut p, &mut a, "browser", "move-down".into());
    dispatch(
        &mut p,
        &mut a,
        "browser",
        Data::map([("viewport", "rows".into()), ("y", 120.into())]),
    );
    dispatch(&mut p, &mut a, "tabs", "new-tab".into());
    assert_eq!(p.tab, 1);
    assert_eq!(field(&a, "selected"), Data::Nil);
    for msg in ["move-down", "open-selected", "move-down"] {
        dispatch(&mut p, &mut a, "browser", msg.into());
    }
    assert_eq!(p.active, child);
    dispatch(&mut p, &mut a, "tabs", "prev-tab".into());
    assert_eq!(p.active, root.path());
    let restored = |path: &Path| Data::from(path.to_str().unwrap());
    assert_eq!(field(&a, "selected"), restored(&child));
    assert_eq!(
        field(&a, "scroll").get("y").and_then(Data::as_i64),
        Some(120)
    );
    dispatch(&mut p, &mut a, "tabs", "next-tab".into());
    assert_eq!(field(&a, "selected"), restored(&child.join("record.txt")));
    dispatch(&mut p, &mut a, "browser", "back".into());
    assert_eq!(p.active, root.path());
    dispatch(&mut p, &mut a, "tabs", "close-tab".into());
    assert_eq!(p.tab, 0);
    dispatch(&mut p, &mut a, "tabs", "close-tab".into());
    assert!(
        a.take_requests()
            .iter()
            .any(|(_, r)| matches!(r, Request::Command(Command::CloseWindow)))
    );
}

#[test]
fn expanded_children_type_select_and_completion_follow_the_displayed_order() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Projects");
    fs::create_dir(&folder).unwrap();
    let child = folder.join("Résumé.pdf");
    fs::write(&child, "sample").unwrap();
    fs::write(root.path().join("program"), "file").unwrap();
    let (mut p, mut a) = browser(root.path());
    let toggle = Data::map([
        ("outline", folder.to_str().unwrap().into()),
        ("index", 1.into()),
    ]);
    dispatch(&mut p, &mut a, "browser", "move-down".into());
    dispatch(&mut p, &mut a, "browser", "step-next".into());
    assert_eq!(a.list("browser", "cabinet-list").unwrap().rows.len(), 3);
    dispatch(&mut p, &mut a, "browser", "step-prev".into());
    assert_eq!(a.list("browser", "cabinet-list").unwrap().rows.len(), 2);
    dispatch(&mut p, &mut a, "browser", toggle.clone());
    assert_eq!(a.list("browser", "cabinet-list").unwrap().rows.len(), 3);
    for key in ["r", "é"] {
        dispatch(
            &mut p,
            &mut a,
            "browser",
            Data::map([("typed", key.into())]),
        );
        assert_eq!(field(&a, "selected").as_str(), child.to_str());
    }
    dispatch(&mut p, &mut a, "browser", toggle);
    assert_eq!(a.list("browser", "cabinet-list").unwrap().rows.len(), 2);
    assert_eq!(field(&a, "selected"), Data::Nil);
    dispatch(&mut p, &mut a, "browser", "goto-open".into());
    dispatch(
        &mut p,
        &mut a,
        "browser",
        Data::map([("modal_value", "~/pr".into())]),
    );
    let suggestions = p.navigation.suggestions.as_ref().unwrap();
    assert_eq!(
        to_json(suggestions)["items"],
        json!([format!("{}/", folder.display())])
    );
}

#[test]
fn spring_load_is_cancelable_and_retains_source_selection() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("folder");
    fs::create_dir(&folder).unwrap();
    let src = root.path().join("source");
    fs::write(&src, "source").unwrap();
    let (mut p, mut a) = browser(root.path());
    let hover = |phase: &str| {
        Data::map([
            ("drop_into", folder.to_str().unwrap().into()),
            ("phase", phase.to_owned().into()),
            ("from", "browser".into()),
            ("alt", true.into()),
            (
                "carry",
                Data::map([("move_path", src.to_str().unwrap().into())]),
            ),
        ])
    };
    dispatch(&mut p, &mut a, "browser", hover("over"));
    assert!(p.navigation.waiting().is_some());
    assert_eq!(
        p.navigation
            .hover
            .as_ref()
            .unwrap()
            .get("action")
            .and_then(Data::as_str),
        Some("Copy")
    );
    dispatch(&mut p, &mut a, "browser", hover("leave"));
    assert!(p.navigation.waiting().is_none());
    dispatch(&mut p, &mut a, "browser", hover("over"));
    p.navigation.spring();
    publish(&mut p, &mut a);
    dispatch(&mut p, &mut a, "browser", "noop".into());
    assert_eq!(p.active, folder);
    dispatch(
        &mut p,
        &mut a,
        "browser",
        Data::map([("drag_end", true.into()), ("phase", "cancel".into())]),
    );
    assert_eq!(p.active, root.path());
    assert!(src.exists());
}

#[test]
fn folder_preferences_survive_a_round_trip_and_missing_tabs_can_close() {
    let root = tempfile::tempdir().unwrap();
    let child = root.path().join("child");
    fs::create_dir(&child).unwrap();
    let (mut p, mut a) = browser(root.path());
    for (key, value) in [("mode", "icons"), ("sort", "size")] {
        dispatch(&mut p, &mut a, "browser", Data::map([(key, value.into())]));
    }
    dispatch(&mut p, &mut a, "browser", "goto-open".into());
    dispatch(
        &mut p,
        &mut a,
        "browser",
        Data::map([("modal_value", "child/".into())]),
    );
    dispatch(&mut p, &mut a, "browser", "modal-submit".into());
    // Path equality ignores trailing and mixed separators, Luau preference keys do not.
    assert_eq!(field(&a, "current").as_str(), child.to_str());
    for (key, value) in [("mode", "list"), ("sort", "kind")] {
        dispatch(&mut p, &mut a, "browser", Data::map([(key, value.into())]));
    }
    dispatch(&mut p, &mut a, "browser", "back".into());
    assert_eq!(field(&a, "mode").as_str(), Some("icons"));
    assert_eq!(p.sort.as_str(), "size");
    dispatch(&mut p, &mut a, "browser", "goto-open".into());
    dispatch(
        &mut p,
        &mut a,
        "browser",
        Data::map([("modal_value", child.to_str().unwrap().into())]),
    );
    dispatch(&mut p, &mut a, "browser", "modal-submit".into());
    assert_eq!(field(&a, "current").as_str(), child.to_str());
    assert_eq!(field(&a, "mode").as_str(), Some("list"));
    dispatch(&mut p, &mut a, "browser", "back".into());
    dispatch(&mut p, &mut a, "tabs", "new-tab".into());
    dispatch(
        &mut p,
        &mut a,
        "browser",
        Data::map([("go", child.to_str().unwrap().into())]),
    );
    assert_eq!(field(&a, "mode").as_str(), Some("list"));
    assert_eq!(p.sort.as_str(), "kind");
    dispatch(&mut p, &mut a, "tabs", "prev-tab".into());
    fs::remove_dir(&child).unwrap();
    dispatch(&mut p, &mut a, "tabs", "next-tab".into());
    assert!(p.last_error.is_some());
    assert_eq!(p.tab, 1);
    dispatch(&mut p, &mut a, "tabs", "close-tab".into());
    assert_eq!(p.tab, 0);
    assert_eq!(p.active, root.path());
}

#[test]
fn external_spring_does_not_need_paths_before_drop_and_cancels_on_exit() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("inbox");
    fs::create_dir(&folder).unwrap();
    let (mut p, mut a) = browser(root.path());
    dispatch(
        &mut p,
        &mut a,
        "browser",
        Data::map([
            ("drop_into", folder.to_str().unwrap().into()),
            ("phase", "over".into()),
            ("external", true.into()),
        ]),
    );
    assert_eq!(
        p.navigation
            .hover
            .as_ref()
            .unwrap()
            .get("action")
            .and_then(Data::as_str),
        Some("Copy")
    );
    p.navigation.spring();
    publish(&mut p, &mut a);
    dispatch(&mut p, &mut a, "browser", "noop".into());
    assert_eq!(p.active, folder);
    dispatch(
        &mut p,
        &mut a,
        "browser",
        Data::map([("external_end", true.into())]),
    );
    assert_eq!(p.active, root.path());
    assert!(p.navigation.hover.is_none());
}
