use {
    crate::{
        lock,
        versions::{
            MOST, files,
            mends::preview::{review, run},
            tests::App,
        },
    },
    moonframe_core::entries::Entries,
    serde_json::{Value, json},
};

const SOURCE: &str = r#"return mod { view = function() return ui.text("old") end }"#;

fn stage(app: &App, entries: &Entries, base: &Value) -> Result<Value, String> {
    run(
        &app.shared,
        "shell",
        &json!({
            "preview_ui":"a", "source_mod":"window-1", "phase":"stage", "base":base, "by":"q", "state":{},
        }),
        Some(entries.clone()),
    )
}

fn proposed(app: &App) {
    crate::versions::mends::tests::said(app, "EDIT main.luau\n<<<<<<<\nold\n=======\nnew\n>>>>>>>");
    lock(&app.shared)
        .versions
        .changes
        .insert((Default::default(), "editor".into()), "q".into());
}

#[test]
fn change_this_checks_the_picked_version_before_prompting() {
    let app = App::new();
    app.file("window-1/main.luau", SOURCE);
    app.turn(&["first"], 1);
    let mut msg = json!({
        "preview_ui":"a","source_mod":"window-1","phase":"prepare","base":app.versions()[0]["id"],
        "instance":"window-1#shown/row#first","target":"main.luau:8","instruction":"Change it"
    });
    let first = run(&app.shared, "shell", &msg, None).unwrap();
    msg["instance"] = json!("window-1#shown/row#second");
    let second = run(&app.shared, "shell", &msg, None).unwrap();
    assert_eq!(first["ask"], second["ask"]);
    let prompt = first["ask"].as_str().unwrap();
    assert!(prompt.contains("main.luau:8"));
    assert!(!prompt.contains("row#first"));
    msg["target"] = json!("row#private:8");
    let fallback = run(&app.shared, "shell", &msg, None).unwrap();
    assert!(!fallback["ask"].as_str().unwrap().contains("private"));
    msg["target"] = json!("main.luau:8");
    app.file("window-1/main.luau", &SOURCE.replace("old", "changed"));
    assert!(
        run(&app.shared, "shell", &msg, None)
            .unwrap_err()
            .contains("Pick")
    );
}

#[test]
fn change_this_rejects_unrenderable_or_abandoned_drafts() {
    let app = App::new();
    let entries = Entries::default();
    let image = r#"return mod { view = function() return ui.column { ui.text("old"), ui.image { "image.png", width = 20, height = 20 } } end }"#;
    app.file("window-1/main.luau", image);
    app.turn(&["first"], 1);
    proposed(&app);
    let err = stage(&app, &entries, &app.versions()[0]["id"]).unwrap_err();
    assert!(err.contains("previewed safely"), "{err}");
    assert!(entries.snapshot().is_empty());
    app.file("window-1/main.luau", SOURCE);
    app.turn(&["first", "second"], 2);
    lock(&app.shared).versions.changes.clear();
    assert!(stage(&app, &entries, &app.versions()[0]["id"]).is_err());
    assert!(entries.snapshot().is_empty());
}

#[test]
fn change_this_reverts_multiple_files_when_history_cannot_be_written() {
    let app = App::new();
    app.file("window-1/main.luau", SOURCE);
    app.file("window-1/part.luau", "return 1");
    let folder = app.mods().join("window-1");
    let before = files::read(&folder).unwrap().unwrap();
    let mut after = before.clone();
    after.insert(
        "main.luau".into(),
        SOURCE.replace("old", "new").into_bytes(),
    );
    after.insert("part.luau".into(), b"return 2".to_vec());
    let result = files::replace_edits(&folder, &before, &after, || {
        assert_eq!(files::read(&folder)?.as_ref(), Some(&after));
        files::put(&folder, b"index").map_err(|e| e.to_string())
    });
    assert!(result.is_err());
    assert_eq!(files::read(&folder).unwrap().as_ref(), Some(&before));
    app.file("window-1/part.luau", "return 3");
    assert!(files::replace_edits(&folder, &before, &after, || Ok(())).is_err());
    assert_eq!(app.text("window-1/part.luau"), "return 3");
}

#[test]
fn change_this_immediate_undo_survives_history_pruning() {
    let app = App::new();
    let entries = Entries::default();
    let mut turns = Vec::new();
    for n in 0..MOST {
        app.file("window-1/main.luau", &format!("{SOURCE}\n-- {n}"));
        turns.push("edit");
        app.turn(&turns, n + 1);
    }
    let first = app.versions().last().unwrap()["id"].clone();
    app.ask("use_version", json!({"use_version":"a","version":first}));
    proposed(&app);
    let draft = stage(&app, &entries, &first).unwrap();
    let applied = run(&app.shared, "shell", &json!({
        "preview_ui":"a","source_mod":"window-1","phase":"apply","base":first,"token":draft["token"],"reviewed":true,
    }), None).unwrap();
    assert_eq!(app.versions().len(), MOST);
    run(&app.shared, "shell", &json!({
        "preview_ui":"a","source_mod":"window-1","phase":"undo","base":applied["version"],"replaced":first,
    }), None).unwrap();
    assert_eq!(app.text("window-1/main.luau"), format!("{SOURCE}\n-- 0"));
    assert_eq!(app.versions().len(), MOST);
}

#[test]
fn change_this_review_shows_actions_even_if_the_label_is_unchanged() {
    let source = r#"ui.button { "Go", msg = "save" }"#;
    let files = |s: &str| files::Files::from([("main.luau".into(), s.as_bytes().to_vec())]);
    let text = review(&files(source), &files(&source.replace("save", "delete"))).unwrap();
    assert!(text.contains("save") && text.contains("delete"));
}

#[test]
fn change_this_release_removes_an_unclaimed_stage_and_is_idempotent() {
    let app = App::new();
    app.file("window-1/main.luau", SOURCE);
    app.turn(&["first"], 1);
    proposed(&app);
    let entries = Entries::default();
    stage(&app, &entries, &app.versions()[0]["id"]).unwrap();
    let (host, _) = crate::tests::host("{}", app.dir.path());
    let mut provider = crate::Chats::default();
    provider.state.clone_from(&app.shared);
    provider
        .release_change(&host, "another", &Value::Null)
        .unwrap();
    assert!(!entries.snapshot().is_empty());
    for _ in 0..2 {
        provider
            .release_change(&host, "editor", &Value::Null)
            .unwrap();
        let state = lock(&app.shared);
        assert!(state.chat("q").is_none());
        assert!(state.chat("a").is_some());
        assert!(state.versions.previews.is_empty());
        assert!(entries.snapshot().is_empty());
    }
}
