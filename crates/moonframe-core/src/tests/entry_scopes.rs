//! A miniapp entry's own components and `style.luau`, and checking one.

use {
    super::*,
    crate::{
        Roots, Slot,
        entries::{Entries, EntryState, RootPolicy, Severity, check, check_in},
    },
    std::sync::{Arc, Mutex},
};

fn in_app(roots: &Roots) -> crate::entries::CheckOptions {
    crate::entries::CheckOptions {
        roots: Some(roots.clone()),
        ..Default::default()
    }
}

fn component(text: &str) -> String {
    format!("return component {{ build = function() return ui.text \"{text}\" end }}")
}

const USES_BADGE: &str =
    r#"local badge = use "badge"; return mod { view = function() return badge {} end }"#;

fn text(workspace: &Workspace, name: &str) -> String {
    let Some(Node::Text(text)) = workspace.slot(name).and_then(|slot| slot.view()) else {
        panic!(
            "no text for {name}: {:?}",
            workspace.slot(name).map(Slot::error)
        );
    };
    text.text.clone()
}

/// An app with the mod `plain` using `badge`, and the entry `user:mini`.
fn setup() -> (tempfile::TempDir, tempfile::TempDir, Entries) {
    let dir = app(&[("plain", USES_BADGE)]);
    write(dir.path(), "components/badge.luau", &component("app"));
    let external = tempfile::tempdir().unwrap();
    write(external.path(), "main.luau", USES_BADGE);
    write(
        external.path(),
        "components/badge.luau",
        &component("entry"),
    );
    let entries = Entries::default();
    entries
        .add_root("user", external.path(), RootPolicy::default())
        .unwrap();
    entries.add_entry("user", "mini", external.path()).unwrap();
    (dir, external, entries)
}

#[test]
fn an_entry_uses_its_own_components_first_and_reloads_them() {
    let (dir, external, entries) = setup();
    let mut workspace = Workspace::open(entries.apply(dir.path().into()), false);
    assert_eq!(text(&workspace, "user:mini"), "entry");
    assert_eq!(text(&workspace, "plain"), "app");
    // The entry's components stay out of the app's catalogue.
    assert_eq!(workspace.components().len(), 1);
    write(
        external.path(),
        "components/badge.luau",
        &component("edited"),
    );
    workspace.reload();
    assert_eq!(text(&workspace, "user:mini"), "edited");
    // Without its own, it falls back to the app's.
    fs::remove_file(external.path().join("components/badge.luau")).unwrap();
    workspace.reload();
    assert_eq!(text(&workspace, "user:mini"), "app");
}

#[test]
fn an_entry_stylesheet_is_scoped_to_its_mod_and_reports_errors() {
    let (dir, external, entries) = setup();
    write(
        external.path(),
        "style.luau",
        r##"return style { rules = { [".hot"] = { color = "#ff0000" } } }"##,
    );
    let mut workspace = Workspace::open(entries.apply(dir.path().into()), false);
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let sink = statuses.clone();
    workspace.on_entry_status(Arc::new(move |status| sink.lock().unwrap().push(status)));
    let selectors =
        |workspace: &Workspace, name: &str| workspace.slot(name).unwrap().rules().selectors();
    assert!(selectors(&workspace, "user:mini").contains(&".hot".to_owned()));
    assert!(!selectors(&workspace, "plain").contains(&".hot".to_owned()));
    let first = statuses.lock().unwrap().last().unwrap().clone();
    assert_eq!(first.state, EntryState::Ok);

    // Colors belong to the app: the error is reported, the last rules stay.
    write(
        external.path(),
        "style.luau",
        r##"return style { colors = { accent = "#00ff00" } }"##,
    );
    workspace.reload();
    let last = statuses.lock().unwrap().last().unwrap().clone();
    assert_eq!(last.state, EntryState::Stale);
    assert!(last.error.unwrap().contains("only `rules`"));
    // The headless check reports it too, by the entry's file.
    let problems: Vec<(String, String)> = workspace
        .problems()
        .into_iter()
        .map(|(name, error)| (name.to_owned(), error.to_string()))
        .collect();
    assert!(
        problems
            .iter()
            .any(|(name, error)| name == "user:mini/style.luau" && error.contains("only `rules`")),
        "{problems:?}"
    );
    assert_ne!(last.revision, first.revision);
    assert!(selectors(&workspace, "user:mini").contains(&".hot".to_owned()));

    write(external.path(), "style.luau", "return style { rules = {} }");
    workspace.reload();
    assert_eq!(
        statuses.lock().unwrap().last().unwrap().state,
        EntryState::Ok
    );
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    assert!(!selectors(&workspace, "user:mini").contains(&".hot".to_owned()));
}

#[test]
fn embedded_entry_files_wait_for_the_files_folder() {
    let entries = Entries::default();
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    entries
        .add_root("builtin", root.path(), RootPolicy::default())
        .unwrap();
    let files: crate::entries::EntryFiles = Arc::new(|folder: &Path| {
        let written = folder.join("hash");
        fs::create_dir_all(&written)?;
        fs::write(
            written.join("main.luau"),
            "return mod { view = function() return ui.text 'hi' end }",
        )?;
        Ok(written)
    });
    assert!(
        entries
            .add_entry_files("missing", "x", files.clone())
            .is_err()
    );
    entries
        .add_entry_files("builtin", "clock", files.clone())
        .unwrap();
    assert!(
        entries.snapshot().is_empty(),
        "nothing written before the folder is known"
    );
    assert!(entries.set_files_dir(cache.path()).is_empty());
    let entry = entries.snapshot().remove("builtin:clock").unwrap();
    assert_eq!(entry.path, cache.path().join("builtin/clock/hash"));
    // Once known, an entry is written at once.
    entries.add_entry_files("builtin", "timer", files).unwrap();
    assert!(entries.snapshot().contains_key("builtin:timer"));
}

#[test]
fn removing_a_waiting_embedded_entry_drops_it() {
    let entries = Entries::default();
    let root = tempfile::tempdir().unwrap();
    entries
        .add_root("builtin", root.path(), RootPolicy::default())
        .unwrap();
    entries
        .add_entry_files(
            "builtin",
            "clock",
            Arc::new(|_: &Path| Err(std::io::Error::other("never"))),
        )
        .unwrap();
    entries.remove_entry("builtin", "clock");
    assert!(entries.set_files_dir(root.path()).is_empty());
}

#[test]
fn check_reports_each_file_and_resolves_components_against_the_app() {
    let (dir, external, _) = setup();
    let policy = RootPolicy::default();
    assert_eq!(check(external.path(), &policy), Vec::new());

    // A component only the app brings: a warning alone, an error in an app
    // without it, nothing in one with it.
    fs::remove_file(external.path().join("components/badge.luau")).unwrap();
    let alone = check(external.path(), &policy);
    assert_eq!(alone.len(), 1, "{alone:?}");
    assert_eq!(alone[0].severity, Severity::Warning);
    let roots = Roots::from(dir.path());
    assert_eq!(
        check_in(external.path(), &policy, &in_app(&roots)),
        Vec::new()
    );
    let bare_app = app(&[]);
    let bare = Roots::from(bare_app.path());
    let missing = check_in(external.path(), &policy, &in_app(&bare));
    assert_eq!(missing[0].severity, Severity::Error);

    write(
        external.path(),
        "components/broken.luau",
        "return component {",
    );
    write(external.path(), "style.luau", "return style { fonts = 1 }");
    write(
        external.path(),
        "main.luau",
        "return mod { view = function() error('boom') end }",
    );
    let found = check_in(external.path(), &policy, &in_app(&roots));
    let files: Vec<_> = found
        .iter()
        .map(|found| found.file.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    assert!(files.contains(&"broken.luau".to_owned()), "{found:?}");
    assert!(files.contains(&"style.luau".to_owned()), "{found:?}");
    assert!(files.contains(&"main.luau".to_owned()), "{found:?}");
    assert!(found.iter().all(|found| found.severity == Severity::Error));

    let empty = tempfile::tempdir().unwrap();
    assert_eq!(check(empty.path(), &policy).len(), 1);
}

#[test]
fn view_problems_reports_reached_owners_and_entry_stylesheets_without_leaks() {
    let dir = app(&[
        (
            "demos",
            r#"return mod { view = function() return ui.text "demos mod" end }"#,
        ),
        (
            "style",
            r#"return mod { view = function() return ui.text "style mod" end }"#,
        ),
        (
            "plain",
            r#"return mod { view = function() return ui.text "plain" end }"#,
        ),
        (
            "host",
            r#"local broken = use "broken"
return mod { view = function()
  return ui.column {
    ui.mount { "user:mini", id = "second" },
    ui.popover { open = false, content = broken { id = "hidden", fail = true }, ui.button { "Open" } },
  }
end }"#,
        ),
        (
            "both",
            r#"return mod { view = function()
  return ui.column {
    ui.mount "user:mini",
    ui.mount { "user:mini", id = "second" },
  }
end }"#,
        ),
    ]);
    // Broken app-wide stylesheet (`style`), broken component demos including
    // `demos/style.luau` (which shares `<owner>/style.luau` with mod `demos`),
    // and a stateful component whose view fails inside a closed popover.
    write(dir.path(), "style.luau", "return style {");
    write(dir.path(), "components/style.luau", &component("style"));
    write(dir.path(), "components/demos/style.luau", "return mod {");
    write(dir.path(), "components/button.luau", &component("button"));
    write(dir.path(), "components/demos/button.luau", "return mod {");
    write(
        dir.path(),
        "components/broken.luau",
        r#"return component {
  init = function() return {} end,
  update = function() end,
  build = function(props)
    if props and props.fail then error("hidden boom") end
    return ui.text "ok"
  end,
}"#,
    );

    // Two external entries with broken stylesheets; `user:mini` mounts `plain`
    // and uses its own stateful component `card`.
    let mini = tempfile::tempdir().unwrap();
    write(
        mini.path(),
        "main.luau",
        r#"local card = use "card"
return mod { view = function()
  return ui.column {
    card { id = "c1" },
    ui.mount { "plain", id = "nested" },
  }
end }"#,
    );
    write(
        mini.path(),
        "components/card.luau",
        r#"return component {
  init = function() return {} end,
  update = function() end,
  build = function() return ui.text "card" end,
}"#,
    );
    write(
        mini.path(),
        "style.luau",
        r##"return style { colors = { accent = "#00ff00" } }"##,
    );

    let other = tempfile::tempdir().unwrap();
    write(
        other.path(),
        "main.luau",
        r#"return mod { view = function() return ui.text "other" end }"#,
    );
    write(
        other.path(),
        "style.luau",
        r##"return style { colors = { accent = "#0000ff" } }"##,
    );

    let entries = Entries::default();
    entries
        .add_root("user", mini.path(), RootPolicy::default())
        .unwrap();
    entries.add_entry("user", "mini", mini.path()).unwrap();
    entries.add_entry("user", "other", other.path()).unwrap();
    let mut workspace = Workspace::open(entries.apply(dir.path().into()), false);
    // A host problem sharing a mod's name (`demos`) must not leak into view reads.
    workspace.clear_host("demos", Some(crate::Error::new("provider down")));

    // Confirm all the workspace-wide problems exist so the non-leak checks below
    // are meaningful. Demo paths keep the host path separator (`\` on Windows).
    let all: Vec<String> = workspace
        .problems()
        .into_iter()
        .map(|(n, _)| n.replace('\\', "/"))
        .collect();
    for expected in [
        "style",
        "demos",
        "demos/style.luau",
        "demos/button.luau",
        "user:mini/style.luau",
        "user:other/style.luau",
        "host/broken#hidden",
    ] {
        assert!(
            all.iter().any(|n| n == expected),
            "missing {expected} in {all:?}"
        );
    }

    let read_problems = |workspace: &Workspace, name: &str| -> Vec<(String, String)> {
        let tree = workspace
            .view_tree(name, &|_| true, &|_, _| None)
            .unwrap_or_else(|err| panic!("view_tree({name}): {err}"));
        workspace
            .view_problems(&tree.owners)
            .into_iter()
            .map(|(n, error)| (n.to_owned(), error.to_string()))
            .collect()
    };
    let read_names = |workspace: &Workspace, name: &str| -> Vec<String> {
        read_problems(workspace, name)
            .into_iter()
            .map(|(n, _)| n)
            .collect()
    };

    // Mod named `demos` never receives `demos/style.luau`, `demos/button.luau`,
    // or a host problem keyed `demos`.
    assert_eq!(read_names(&workspace, "demos"), Vec::<String>::new());
    // Mod named `style` never receives the app-wide stylesheet error.
    assert_eq!(read_names(&workspace, "style"), Vec::<String>::new());
    // Reading an entry directly reports its stylesheet error and no other entry's.
    assert_eq!(read_names(&workspace, "user:mini"), vec![
        "user:mini/style.luau"
    ]);
    // Reading a mod that mounts only a copy (`user:mini#second`) reports the entry's
    // stylesheet error, and never a hidden component inside a closed popover.
    assert_eq!(read_names(&workspace, "host"), vec!["user:mini/style.luau"]);
    // Reaching both the entry and a mounted copy reports its stylesheet error once.
    assert_eq!(read_names(&workspace, "both"), vec!["user:mini/style.luau"]);
    // Reading a component instance inside the entry reports its entry's stylesheet.
    assert_eq!(read_names(&workspace, "user:mini/card#c1"), vec![
        "user:mini/style.luau"
    ]);
    // Reading a non-entry mod mounted inside `user:mini` directly never leaks
    // `user:mini`'s stylesheet error across the mount boundary.
    assert_eq!(read_names(&workspace, "plain#nested"), Vec::<String>::new());

    // A reached owner's own error is still reported, without any leaked demo or
    // host problem.
    workspace.refuse("demos", crate::Error::new("own failure"));
    assert_eq!(read_problems(&workspace, "demos"), vec![(
        "demos".to_owned(),
        "own failure".to_owned()
    )]);
}
