//! Two apps with one vault open (Commonplace, and Simple with its plugin):
//! what a wiki run writes in one stays the run's in the other, and what a
//! person writes in either is theirs in both.

use {super::*, crate::Actor, std::time::Duration};

type App = (Provider, Handle, Seen);

/// Ticks `app` until `done`, as the app does while it is open.
fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    for _ in 0..600 {
        app.0.tick(&app.1);
        if done(app) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("never: {what}");
}

fn begin(app: &mut App, title: &str) -> Value {
    wiki(
        &mut app.0,
        &app.1,
        &app.2,
        json!({ "begin": { "op": "ingest", "title": title } }),
    )
}

fn save(app: &mut App, path: &str, text: &str, base: Option<&str>) {
    ask(
        &mut app.0,
        &app.1,
        "wiki",
        json!({ "save": { "path": path, "text": text, "base": base }, "id": path }),
    );
}

/// The newest answer to a save of `path`.
fn saved(app: &App, path: &str) -> Option<Value> {
    last(&app.2, "wiki", |msg| {
        msg["reply"] == path && msg["action"] == "save"
    })
}

fn sweep(app: &App) {
    app.0.vault.as_ref().unwrap().absorb_external().unwrap();
}

/// Who made each commit that changed `path`, newest first.
fn actors(app: &App, path: &str) -> Vec<Option<Actor>> {
    let history = app.0.vault.as_ref().unwrap().history().unwrap();
    history
        .log_path(path, 20, None)
        .unwrap()
        .into_iter()
        .map(|entry| entry.actor)
        .collect()
}

#[test]
fn a_run_in_one_app_is_left_alone_by_the_other() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let mut first = start(&root);
    let mut second = start(&root);

    let begun = begin(&mut first, "Rollei");
    assert_eq!(begun["ok"], true, "{begun}");
    let run = begun["run"].as_str().unwrap().to_string();
    write(&root, "wiki/Rollei.md", PAGE);
    write(&root, "notes/Mine.md", "# Mine\n");

    // The other app takes in the person's note, and not the run's page.
    sweep(&second);
    assert_eq!(actors(&second, "notes/Mine.md"), [Some(Actor::External)]);
    assert!(actors(&second, "wiki/Rollei.md").is_empty());

    // It can neither start a run, nor end this one.
    for refused in [
        begin(&mut second, "Leica"),
        wiki(
            &mut second.0,
            &second.1,
            &second.2,
            json!({ "finish": run }),
        ),
    ] {
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(
            refused["error"].as_str().unwrap().contains("another app"),
            "{refused}"
        );
    }

    // A save there of a page the run may write waits for its end.
    let index = fs::read_to_string(root.join("index.md")).unwrap();
    save(
        &mut second,
        "index.md",
        &format!("{index}\nMine too.\n"),
        Some(&index),
    );
    until(&mut second, "the save is held", |app| {
        saved(app, "index.md").is_some_and(|answer| answer["kept"] == true)
    });
    assert_eq!(fs::read_to_string(root.join("index.md")).unwrap(), index);

    let finished = wiki(&mut first.0, &first.1, &first.2, json!({ "finish": run }));
    assert_eq!(finished["record"]["status"], "review", "{finished}");
    until(&mut second, "the held save is written", |app| {
        saved(app, "index.md").is_some_and(|answer| answer["ok"] == true)
    });
    assert!(
        fs::read_to_string(root.join("index.md"))
            .unwrap()
            .contains("Mine too.")
    );
    assert_eq!(actors(&second, "wiki/Rollei.md"), [Some(Actor::Assistant)]);
    // Decided from the other app, which may start one of its own now.
    let rejected = wiki(
        &mut second.0,
        &second.1,
        &second.2,
        json!({ "reject": run }),
    );
    assert_eq!(rejected["ok"], true, "{rejected}");
    assert!(!root.join("wiki/Rollei.md").exists());
    assert_eq!(begin(&mut second, "Leica")["ok"], true);
}

#[test]
fn opening_a_second_app_does_not_cut_a_run_short() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let mut first = start(&root);
    let run = begin(&mut first, "Rollei")["run"]
        .as_str()
        .unwrap()
        .to_string();
    write(&root, "wiki/Rollei.md", PAGE);

    let second = start(&root);
    assert!(actors(&second, "wiki/Rollei.md").is_empty());
    let going = super::super::load(&root);
    assert_eq!(going.last().unwrap().status, super::super::Status::Running);

    let finished = wiki(&mut first.0, &first.1, &first.2, json!({ "finish": run }));
    assert_eq!(finished["record"]["status"], "review", "{finished}");
}

#[test]
fn a_run_whose_app_quits_is_salvaged_by_the_other() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let mut first = start(&root);
    let mut second = start(&root);
    assert_eq!(begin(&mut first, "Rollei")["ok"], true);
    write(&root, "wiki/Rollei.md", PAGE);
    drop(first);

    // Before it is salvaged it is still not the person's, and nor is what an
    // agent that outlived its app writes.
    sweep(&second);
    assert!(actors(&second, "wiki/Rollei.md").is_empty());
    second.0.tick(&second.1);
    write(&root, "wiki/Late.md", PAGE);
    sweep(&second);
    assert!(actors(&second, "wiki/Late.md").is_empty());
    assert_eq!(begin(&mut second, "Leica")["ok"], false);
    until(&mut second, "the run is salvaged", |_| {
        super::super::load(&root)
            .last()
            .is_some_and(|run| run.status == super::super::Status::Review)
    });
    for page in ["wiki/Rollei.md", "wiki/Late.md"] {
        assert_eq!(actors(&second, page), [Some(Actor::Assistant)]);
    }
    assert_eq!(begin(&mut second, "Leica")["ok"], true);
}

#[test]
fn an_edit_in_one_app_shows_in_the_other_as_the_persons() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let mut first = start(&root);
    let mut second = start(&root);
    let path = "notes/Welcome.md";
    ask(
        &mut second.0,
        &second.1,
        "wiki",
        json!({ "watch": { "id": "note", "kind": "note", "path": path } }),
    );
    let before = fs::read_to_string(root.join(path)).unwrap();
    let after = format!("{before}\nWritten in the first app.\n");
    save(&mut first, path, &after, Some(&before));
    until(&mut first, "the save is written", |app| {
        saved(app, path).is_some_and(|answer| answer["ok"] == true)
    });
    until(&mut second, "the edit shows", |app| {
        view(&app.2, "wiki", "note")
            .is_some_and(|note| note.to_string().contains("Written in the first app."))
    });
    sweep(&second);
    assert_eq!(actors(&second, path).first(), Some(&Some(Actor::You)));
}

#[test]
fn both_apps_editing_one_note_lose_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    write(
        &root,
        "notes/Trip.md",
        "# Trip\n\nTop.\n\nMiddle.\n\nEnd.\n",
    );
    let mut first = start(&root);
    let mut second = start(&root);
    let path = "notes/Trip.md";
    let base = fs::read_to_string(root.join(path)).unwrap();
    let write_both = |first: &mut App, second: &mut App, one: &str, two: &str, base: &str| {
        for (app, text) in [(first, one), (second, two)] {
            app.2.lock().unwrap().clear();
            save(app, path, text, Some(base));
            until(app, "the save is written", |app| {
                saved(app, path).is_some_and(|answer| answer["ok"] == true)
            });
        }
    };

    // Different paragraphs: both are in the note.
    write_both(
        &mut first,
        &mut second,
        &base.replace("Top.", "Top, by train."),
        &base.replace("End.", "End, by boat."),
        &base,
    );
    let merged = fs::read_to_string(root.join(path)).unwrap();
    assert!(merged.contains("by train") && merged.contains("by boat"));

    // The same line: one stays in the note, the other in a copy beside it.
    write_both(
        &mut first,
        &mut second,
        &merged.replace("Middle.", "Middle, walking."),
        &merged.replace("Middle.", "Middle, cycling."),
        &merged,
    );
    let all: String = fs::read_dir(root.join("notes"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|file| file.file_name().to_string_lossy().starts_with("Trip"))
        .map(|file| fs::read_to_string(file.path()).unwrap())
        .collect();
    assert!(all.contains("walking") && all.contains("cycling"), "{all}");
}

#[test]
fn no_run_begins_while_another_app_records_outside_edits() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let mut first = start(&root);
    let second = start(&root);
    // What the sweep holds from its look at the lock until its commit.
    let sweeping = (second.0.vault.as_ref().unwrap().run_lock().claim()).unwrap();
    let refused = begin(&mut first, "Rollei");
    assert_eq!(refused["ok"], false, "{refused}");
    drop(sweeping);
    assert_eq!(begin(&mut first, "Rollei")["ok"], true);
}

#[cfg(unix)]
#[test]
fn a_lock_folder_leading_elsewhere_is_left_alone() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    drop(start(&root));
    let elsewhere = temp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let theirs = elsewhere.join("run.lock");
    fs::write(&theirs, "theirs").unwrap();
    let folder = root.join(".commonplace/wiki");
    let _ = fs::remove_dir_all(&folder);
    std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
    let mut app = start(&root);
    assert_eq!(begin(&mut app, "Rollei")["ok"], false);
    // Outside edits are still recorded.
    write(&root, "notes/Mine.md", "# Mine\n");
    sweep(&app);
    assert_eq!(actors(&app, "notes/Mine.md"), [Some(Actor::External)]);
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "theirs");
}

#[test]
fn only_the_readers_named_read_the_notes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host_with(&root, json!({ "readers": ["notes#shown"] }));
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    let watch = json!({ "watch": { "id": "note", "kind": "note", "path": "notes/Welcome.md" } });
    for from in ["other", "notes", "notes#mine", "other/notes#shown"] {
        ask(&mut provider, &host, from, watch.clone());
        let answer = view(&seen, from, "note").unwrap();
        assert!(
            answer["error"].is_string() && answer["text"].is_null(),
            "{from}: {answer}"
        );
    }
    // Whatever else the message holds.
    for mut asked in [
        watch.clone(),
        json!({ "live": { "block": "note", "queries": { "all": { "kind": "query" } } } }),
    ] {
        asked["a"] = json!(true);
        ask(&mut provider, &host, "sly", asked);
        let answer = last(&seen, "sly", |_| true).unwrap();
        seen.lock().unwrap().retain(|(to, _)| to != "sly");
        let refused = answer["data"]["error"].as_str().unwrap_or_default();
        assert!(refused.contains("may not read"), "{answer}");
    }
    // Everyone is told the vault is there, and only a reader what it holds.
    assert_eq!(
        last(&seen, "app", |_| true).unwrap(),
        json!({ "available": true, "status": "ready" })
    );
    let summary = json!({ "watch": { "id": "summary", "kind": "summary" } });
    ask(&mut provider, &host, "other", summary.clone());
    assert!(view(&seen, "other", "summary").unwrap()["error"].is_string());
    ask(&mut provider, &host, "notes#shown", summary);
    let told = view(&seen, "notes#shown", "summary").unwrap();
    assert!(
        told["counts"]["all"].is_u64() && told["vault"]["path"].is_string(),
        "{told}"
    );
    for from in ["notes#shown", "notes#shown/page"] {
        ask(&mut provider, &host, from, watch.clone());
        assert!(view(&seen, from, "note").unwrap()["text"].is_string());
    }
}

#[test]
fn a_lock_file_that_is_a_link_is_left_alone() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    drop(start(&root));
    let theirs = temp.path().join("theirs");
    fs::write(&theirs, "theirs").unwrap();
    let lock = root.join(".commonplace/wiki/run.lock");
    fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let _ = fs::remove_file(&lock);
    if symlink(&theirs, &lock).is_err() {
        // Windows lets only some accounts make links.
        return;
    }
    let mut app = start(&root);
    assert_eq!(begin(&mut app, "Rollei")["ok"], false);
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "theirs");
}
