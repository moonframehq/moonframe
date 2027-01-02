use {
    super::*,
    crate::{Phase, tests as shared_tests},
    herdr_chat_protocol::Transcript,
    std::time::{Duration, Instant},
};

pub(super) struct App {
    pub(super) dir: tempfile::TempDir,
    pub(super) shared: Shared,
    host: Handle,
    seen: shared_tests::Seen,
}

pub(super) fn transcript(status: &str, prompts: &[&str]) -> Transcript {
    let mut whole = serde_json::to_value(Transcript::new("Claude")).unwrap();
    whole["status"] = json!({ "state": status });
    whole["entries"] = prompts
        .iter()
        .enumerate()
        .map(|(at, text)| {
            json!({ "id": at + 1, "kind": { "type": "user", "files": 0, "text": text } })
        })
        .collect();
    serde_json::from_value(whole).unwrap()
}

impl App {
    pub(super) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("user/mods/window-1")).unwrap();
        let (host, seen) = shared_tests::host("{}", dir.path());
        let app = Self {
            shared: Arc::default(),
            host,
            seen,
            dir,
        };
        app.chat("a", "window-1");
        lock(&app.shared).versions = app.restored();
        app
    }

    fn restored(&self) -> Versions {
        let editable = Editable {
            layers: vec![("user".to_owned(), self.dir.path().join("user"))],
            ..Editable::default()
        };
        let kept = Some(self.dir.path().join("kept"));
        let cwds: Vec<String> = lock(&self.shared)
            .chats
            .iter()
            .map(|chat| chat.cwd.clone())
            .collect();
        Versions::restore(kept, Some(&editable), Some(&cwds))
    }

    pub(super) fn chat(&self, id: &str, window: &str) {
        let cwd = self.mods().join(window);
        fs::create_dir_all(&cwd).unwrap();
        let cwd = cwd.display().to_string();
        let mut chat = Chat::starting(id.into(), "shell".into(), "claude".into(), cwd);
        chat.phase = Phase::Live;
        lock(&self.shared).chats.push(chat);
        lock(&self.shared).shown.show(id, |_| false);
    }

    pub(super) fn mods(&self) -> PathBuf {
        self.dir.path().join("user/mods")
    }

    pub(super) fn file(&self, path: &str, text: &str) {
        files::put(&self.mods().join(path), text.as_bytes()).unwrap();
    }

    pub(super) fn text(&self, path: &str) -> String {
        fs::read_to_string(self.mods().join(path)).unwrap_or_default()
    }

    /// A turn that ends after `prompts`, looked at as the provider does.
    pub(super) fn turn(&self, prompts: &[&str], versions: usize) {
        lock(&self.shared).chats[0].transcript = Some(transcript("idle", prompts));
        watch(&self.shared, &self.host);
        let until = Instant::now() + Duration::from_secs(20);
        // A turn without edits leaves the count unchanged. Wait until the
        // reader has finished before the next turn can change the files.
        loop {
            let state = lock(&self.shared);
            if !state.versions.waits(&state.chats[0]) {
                if versions == 0 {
                    assert!(shared(&state)["window-1"].is_null());
                } else {
                    assert_eq!(shared(&state)["window-1"]["count"], versions);
                }
                return;
            }
            drop(state);
            assert!(Instant::now() < until, "no version {versions}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn tell(
        &self,
        action: &'static str,
        message: &Value,
    ) -> Result<Option<Value>, String> {
        handle(
            &self.shared,
            &self.host,
            ("shell/x#1", "shell"),
            action,
            message,
        )
    }

    pub(super) fn ask(&self, action: &'static str, message: Value) -> Value {
        self.tell(action, &message).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let found = shared_tests::replies(&self.seen)
                .into_iter()
                .find(|reply| reply["action"] == action);
            if let Some(found) = found {
                self.seen.lock().unwrap().clear();
                return found;
            }
            assert!(Instant::now() < until, "no answer to {action}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn versions(&self) -> Vec<Value> {
        let answer = self.ask("versions_of", json!({ "versions_of": "a" }));
        answer["list"].as_array().unwrap().clone()
    }

    pub(super) fn titles(&self) -> Vec<String> {
        let title = |version: &Value| version["title"].as_str().unwrap().to_owned();
        self.versions().iter().map(title).collect()
    }
}

pub(super) fn state(ticked: u32) -> Value {
    json!({ "#shown": { "ticked": ticked } })
}

/// A window made in one turn and changed in the next.
fn two_versions() -> App {
    let app = App::new();
    plan(&app);
    calendar(&app);
    app
}

fn plan(app: &App) {
    app.file("window-1/main.luau", "a plan");
    app.turn(&["Plan my half marathon"], 1);
}

fn calendar(app: &App) {
    app.file("window-1/main.luau", "a calendar");
    app.file("window-1/components/day.luau", "a day");
    app.turn(&["Plan my half marathon", "Make it a calendar\nplease"], 2);
}

#[test]
fn each_turn_that_changed_the_window_is_a_version_named_by_what_was_asked() {
    let app = two_versions();
    assert_eq!(app.titles(), [
        "Make it a calendar",
        "Plan my half marathon"
    ]);
    assert_eq!(app.versions()[0]["current"], true);
    // One that only talked is none, nor is one still running.
    app.turn(&["Plan", "Calendar", "Thanks"], 2);
    app.file("window-1/main.luau", "half written");
    lock(&app.shared).chats[0].transcript = Some(transcript("working", &["1", "2", "3", "4"]));
    watch(&app.shared, &app.host);
    assert_eq!(app.versions().len(), 2);
    // The next launch has them.
    lock(&app.shared).versions = app.restored();
    assert_eq!(app.titles().len(), 2);
}

#[test]
fn going_back_brings_the_files_and_what_was_ticked_and_can_be_undone() {
    let app = App::new();
    plan(&app);
    let plan = app.versions()[0]["id"].clone();
    let looks = |name: &str| json!({ "marks": name });
    app.tell(
        "keep_state",
        &json!({ "keep_state": "a", "version": plan, "state": state(3), "sketch": looks("list") }),
    )
    .unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while app.versions()[0]["sketch"].is_null() {
        assert!(Instant::now() < until, "no picture kept");
    }
    calendar(&app);
    // Read as the turn ended, when the calendar was drawn already: it is not
    // what the plan kept.
    let job = {
        let state = lock(&app.shared);
        state.versions.job(&state.chats[0]).unwrap()
    };
    let late = Now::of(&json!({ "state": state(8), "sketch": looks("calendar") }));
    note_state(&app.shared, &job, plan.as_str().unwrap(), &late).unwrap();
    assert_eq!(app.versions()[1]["sketch"], looks("list"));
    // Changed by hand since the turn: that is not lost either.
    app.file("window-1/main.luau", "a calendar, moved");
    let back = app.ask(
        "use_version",
        json!({ "use_version": "a", "version": plan, "state": state(9) }),
    );
    assert_eq!(back["ok"], true, "{back}");
    assert_eq!(back["mod"], "window-1");
    assert_eq!(back["version"], plan);
    assert_eq!(back["title"], "Plan my half marathon");
    assert_eq!(back["state"], state(3));
    assert_eq!(app.text("window-1/main.luau"), "a plan");
    // What only the later version had is gone with it.
    assert!(!app.mods().join("window-1/components/day.luau").exists());
    let list = app.versions();
    assert_eq!(list.len(), 3);
    assert_eq!(list[2]["current"], true);
    let context = lock(&app.shared).chats[0].context.clone().unwrap();
    assert!(context.contains("Read them again"), "{context}");

    let undone = app.ask(
        "use_version",
        json!({ "use_version": "a", "version": back["replaced"] }),
    );
    assert_eq!(undone["state"], state(9));
    assert_eq!(app.text("window-1/main.luau"), "a calendar, moved");
    assert_eq!(app.text("window-1/components/day.luau"), "a day");
    // It made no more versions, as each was one already.
    assert_eq!(app.versions().len(), 3);
}

#[test]
fn a_saved_ui_stays_as_it_was_until_it_is_updated() {
    let app = two_versions();
    let saved = app.ask(
        "save_ui",
        json!({ "save_ui": "a", "name": " Run calendar ", "title": "Half marathon", "state": state(1) }),
    );
    let id = saved["saved"].as_str().unwrap().to_owned();
    assert_eq!(id, "saved-1");
    assert_eq!(app.text("saved-1/main.luau"), "a calendar");
    assert_eq!(app.text("saved-1/components/day.luau"), "a day");
    // Exactly the public metadata, including the workflow's creation stamp.
    let created = lock(&app.shared).versions.saved(&id).unwrap().created;
    let listed = json!([{
        "id": "saved-1", "name": "Run calendar", "from": "Half marathon",
        "created": created.to_string(),
    }]);
    assert_eq!(lock(&app.shared).versions.shared(), listed);
    assert_eq!(app.versions()[0]["title"], "Run calendar");
    let changed = || shared(&lock(&app.shared))["window-1"]["changed"].clone();
    assert_eq!(changed(), false);

    app.file("window-1/main.luau", "a calendar with rain");
    app.turn(&["a", "b", "Add the weather"], 3);
    assert_eq!(changed(), true);
    assert_eq!(app.text("saved-1/main.luau"), "a calendar");
    // Back to it, and to the change again.
    let back = app.ask("use_saved", json!({ "use_saved": "a", "state": state(2) }));
    assert_eq!(
        (&back["title"], &back["state"]),
        (&json!("Run calendar"), &state(1))
    );
    assert_eq!(app.text("window-1/main.luau"), "a calendar");
    assert_eq!(changed(), false);
    app.ask(
        "use_version",
        json!({ "use_version": "a", "version": back["replaced"] }),
    );
    assert_eq!(changed(), true);

    let updated = app.ask("update_ui", json!({ "update_ui": "a", "state": state(5) }));
    assert_eq!(updated["saved"], "saved-1");
    assert_eq!(changed(), false);
    assert_eq!(app.text("saved-1/main.luau"), "a calendar with rain");
    let list = app.versions();
    assert_eq!(list[0]["title"], "Run calendar");
    assert_eq!(list[1]["title"], "Make it a calendar");

    app.ask("rename_ui", json!({ "rename_ui": id, "name": "Runs" }));
    lock(&app.shared).versions = app.restored();
    let listed = app.ask("list_ui", json!({ "list_ui": true }));
    assert_eq!(listed["list"][0]["name"], "Runs");
    // It outlives its chat, whose versions do not.
    let chat = lock(&app.shared).chats.remove(0);
    closed(&app.shared, &[(chat.id, chat.cwd)]);
    assert_eq!(app.text("saved-1/main.luau"), "a calendar with rain");
    let until = Instant::now() + Duration::from_secs(20);
    while app.dir.path().join("kept/window-1").exists() {
        assert!(Instant::now() < until, "its versions are still there");
    }
    app.ask("delete_ui", json!({ "delete_ui": id }));
    assert!(!app.mods().join("saved-1").exists());
    assert_eq!(lock(&app.shared).versions.shared(), json!([]));
}

#[test]
fn a_new_chat_starts_from_a_copy_of_a_saved_ui() {
    let app = two_versions();
    app.ask(
        "save_ui",
        json!({ "save_ui": "a", "name": "Runs", "state": state(4) }),
    );
    for (id, window, linked) in [("b", "window-2", false), ("c", "window-3", true)] {
        app.chat(id, window);
        let seed = json!({ "start": "claude", "seed": "saved-1", "linked": linked });
        let seed = Seed::of(&app.shared, &seed).unwrap().unwrap();
        assert_eq!(seed.plant(&app.shared, id).unwrap(), Some(state(4)));
        assert_eq!(app.text(&format!("{window}/main.luau")), "a calendar");
        assert!(!app.mods().join(window).join(RECORD_FILE).exists());
        let windows = shared(&lock(&app.shared));
        assert_eq!(windows[window]["count"], 1);
        assert_eq!(windows[window]["saved"] == "saved-1", linked);
    }
    assert!(Seed::of(&app.shared, &json!({ "seed": "../window-1" })).is_err());
    assert!(Seed::of(&app.shared, &json!({})).unwrap().is_none());
}

const RECORD_FILE: &str = files::RECORD;

#[test]
fn what_is_not_the_senders_or_not_ready_is_refused() {
    let app = two_versions();
    let other = |action, message: Value| {
        handle(&app.shared, &app.host, ("other", "other"), action, &message)
    };
    assert!(other("versions_of", json!({ "versions_of": "a" })).is_err());
    assert!(other("read_app_spec", json!({ "read_app_spec": "a" })).is_err());
    assert!(other("write_app_spec", json!({ "write_app_spec": "a" })).is_err());
    assert!(
        app.tell("save_ui", &json!({ "save_ui": "a", "name": " " }))
            .is_err()
    );
    let gone = app.ask(
        "use_version",
        json!({ "use_version": "a", "version": "../../x" }),
    );
    assert_eq!(gone["ok"], false);
    assert_eq!(app.text("window-1/main.luau"), "a calendar");
    let gone = app.ask("delete_ui", json!({ "delete_ui": "window-1" }));
    assert_eq!(gone["ok"], false);
    lock(&app.shared).chats[0].transcript = Some(transcript("working", &["a"]));
    let busy = app.tell(
        "use_version",
        &json!({ "use_version": "a", "version": "x" }),
    );
    assert!(busy.unwrap_err().contains("still changing"));
}

#[test]
fn the_oldest_versions_go_but_never_the_one_shown_or_saved() {
    let app = App::new();
    let mut prompts = Vec::new();
    for at in 0..MOST + 4 {
        app.file("window-1/main.luau", &format!("take {at}"));
        prompts.push("Again");
        app.turn(&prompts, (at + 1).min(MOST + usize::from(at > 0)));
        if at == 0 {
            app.ask("save_ui", json!({ "save_ui": "a", "name": "First" }));
        }
    }
    assert_eq!(app.titles().last().unwrap(), "First");
    // Each with its folder, and the index; the last turn may still be read.
    let folders = || fs::read_dir(app.dir.path().join("kept/window-1")).unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while folders().count() != app.versions().len() + 1 {
        assert!(Instant::now() < until, "a version left its folder");
    }
}

#[cfg(unix)]
#[test]
fn a_window_with_a_link_for_a_folder_is_not_written_through() {
    let app = App::new();
    app.file("window-1/main.luau", "a plan");
    app.file("window-1/components/day.luau", "a day");
    app.turn(&["Plan"], 1);
    app.file("window-1/main.luau", "a calendar");
    app.turn(&["Plan", "Calendar"], 2);
    let outside = tempfile::tempdir().unwrap();
    let components = app.mods().join("window-1/components");
    fs::remove_dir_all(&components).unwrap();
    std::os::unix::fs::symlink(outside.path(), &components).unwrap();
    let plan = app.versions()[1]["id"].clone();
    let back = app.ask(
        "use_version",
        json!({ "use_version": "a", "version": plan }),
    );
    assert_eq!(back["ok"], false, "{back}");
    assert!(
        back["error"].as_str().unwrap().contains("is a link"),
        "{back}"
    );
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    // And the window is as it was.
    assert_eq!(app.text("window-1/main.luau"), "a calendar");
}

/// With a history a chat leaves memory while its versions stay, and a version
/// may still be being made of it as it goes.
#[test]
fn a_chat_that_only_left_memory_keeps_its_versions() {
    let app = two_versions();
    let (job, chat) = {
        let mut state = lock(&app.shared);
        let job = state.versions.job(&state.chats[0]).unwrap();
        (job, state.chats.remove(0))
    };
    let index = app.dir.path().join("kept/window-1").join(INDEX);
    let change = || change(&app.shared, &job, &Now::default(), |_, _, _| Ok(()));
    change().unwrap();
    assert!(index.exists());
    let restored = |cwds: Option<&[String]>| {
        let editable = Editable {
            layers: vec![("user".to_owned(), app.dir.path().join("user"))],
            ..Editable::default()
        };
        let kept = Some(app.dir.path().join("kept"));
        Versions::restore(kept, Some(&editable), cwds).windows.len()
    };
    assert_eq!(restored(Some(std::slice::from_ref(&chat.cwd))), 1);
    // The history could not be read, so nobody knows whose they are.
    assert_eq!(restored(None), 1);
    assert!(index.exists());
    closed(&app.shared, &[(chat.id, chat.cwd)]);
    change().unwrap();
    assert!(!index.exists());
    assert!(lock(&app.shared).versions.windows.is_empty());
}

/// Waits for the answer to `action`, asked with [`App::tell`].
fn answered(app: &App, action: &str) -> Value {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let replies = shared_tests::replies(&app.seen);
        if let Some(found) = replies.into_iter().find(|reply| reply["action"] == action) {
            return found;
        }
        assert!(Instant::now() < until, "no answer to {action}");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_saved_ui_renamed_or_deleted_during_an_update_loses_nothing() {
    let app = two_versions();
    app.ask(
        "save_ui",
        json!({ "save_ui": "a", "name": "Runs", "state": state(1) }),
    );
    let work = Arc::clone(&lock(&app.shared).versions.work);
    // An update is half done.
    let updating = work.lock().unwrap();
    let mut saved = lock(&app.shared).versions.saved("saved-1").unwrap().clone();
    let rename = json!({ "rename_ui": "saved-1", "name": "Races" });
    app.tell("rename_ui", &rename).unwrap();
    thread::sleep(Duration::from_millis(50));
    saved.state = Some(state(2));
    put(&app.shared, &saved);
    drop(updating);
    assert_eq!(answered(&app, "rename_ui")["ok"], true);
    lock(&app.shared).versions = app.restored();
    let kept = lock(&app.shared).versions.saved("saved-1").unwrap().clone();
    assert_eq!((kept.name.as_str(), kept.state), ("Races", Some(state(2))));

    let work = Arc::clone(&lock(&app.shared).versions.work);
    let updating = work.lock().unwrap();
    let delete = json!({ "delete_ui": "saved-1" });
    app.tell("delete_ui", &delete).unwrap();
    thread::sleep(Duration::from_millis(50));
    // Not taken from under the update, which would write part of it again.
    assert_eq!(app.text("saved-1/main.luau"), "a calendar");
    drop(updating);
    assert_eq!(answered(&app, "delete_ui")["ok"], true);
    assert!(!app.mods().join("saved-1").exists());
}

#[test]
fn a_chat_waits_until_its_window_is_kept_as_the_turn_left_it() {
    let app = App::new();
    plan(&app);
    let waits = || {
        let state = lock(&app.shared);
        state.versions.waits(&state.chats[0])
    };
    let until = Instant::now() + Duration::from_secs(20);
    while waits() {
        assert!(Instant::now() < until, "the plan is still being kept");
        thread::sleep(Duration::from_millis(5));
    }
    // The next turn waits from the moment this one ended until it is kept.
    app.file("window-1/main.luau", "a calendar");
    lock(&app.shared).chats[0].transcript = Some(transcript("idle", &["Plan", "Calendar"]));
    assert!(waits());
    let work = Arc::clone(&lock(&app.shared).versions.work);
    let busy = work.lock().unwrap();
    watch(&app.shared, &app.host);
    assert!(waits());
    drop(busy);
    app.turn(&["Plan", "Calendar"], 2);
    while waits() {
        assert!(Instant::now() < until, "the calendar is still being kept");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn share_only_the_saved_snapshot_even_after_the_chat_is_gone() {
    let app = two_versions();
    app.ask(
        "save_ui",
        json!({
            "save_ui":"a", "name":"Calendar", "title":"Private chat", "state":state(3),
            "sketch":{"private":"preview"}
        }),
    );
    let list = app.ask("list_ui", json!({"list_ui":true}));
    let updated = &list["list"][0]["updated"];
    app.file("window-1/main.luau", "later edits");
    lock(&app.shared).chats.clear();
    let path = app.dir.path().join("calendar");
    let send = json!({"send_ui":"saved-1","updated":updated,"to":path,"state":state(9)});
    assert!(app.tell("send_ui", &send).is_err());
    moonframe_providers::grant_save("shell/x#1", &path);
    let answer = app.ask("send_ui", send.clone());
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["left_out"], json!([]));
    let to = path.with_extension("simple");
    assert_eq!(answer["path"], json!(to));
    let copy = crate::copy::Copy::read(&to).unwrap();
    assert_eq!(copy.title, "Calendar");
    assert!(copy.from.is_none() && copy.messages.is_empty());
    assert_eq!(copy.state, Some(state(3)));
    copy.unpack(&app.dir.path().join("received")).unwrap();
    let window = app.dir.path().join("received/window");
    assert_eq!(
        fs::read_to_string(window.join("main.luau")).unwrap(),
        "a calendar"
    );
    assert_eq!(
        fs::read_to_string(window.join("components/day.luau")).unwrap(),
        "a day"
    );
    assert!(!window.join("saved.json").exists());
    assert!(!window.join("APP.md").exists());

    moonframe_providers::grant_save("shell/x#1", &path);
    assert_eq!(app.ask("send_ui", send)["ok"], false);
    for id in ["saved-1", "../window-1"] {
        let stale = json!({"send_ui":id,"updated":"0"});
        assert_eq!(app.ask("send_ui", stale)["ok"], false);
    }
    fs::remove_file(app.mods().join("saved-1/main.luau")).unwrap();
    moonframe_providers::grant_save("shell/x#1", &to);
    let missing = json!({"send_ui":"saved-1","updated":updated,"to":to});
    assert_eq!(app.ask("send_ui", missing)["ok"], false);
    assert_eq!(crate::copy::Copy::read(&to).unwrap(), copy);
}

#[test]
fn sharing_warns_about_referenced_boards_before_writing_and_after_restore() {
    let app = two_versions();
    let mut state = json!({
        "#shown/nested#one/diagram-board#b": {"board":"flow"},
        "#shown/other#b": {"board":"unrelated"}
    });
    app.ask(
        "save_ui",
        json!({"save_ui":"a", "name":"Diagram", "state":state}),
    );
    let listed = || app.ask("list_ui", json!({"list_ui":true}))["list"][0].clone();
    assert_eq!(listed()["missing_board"], true);
    let restored = app.restored();
    lock(&app.shared).versions = restored;
    let card = listed();
    assert_eq!(card["missing_board"], true);
    let path = app.dir.path().join("diagram.simple");
    moonframe_providers::grant_save("shell/x#1", &path);
    let answer = app.ask(
        "send_ui",
        json!({"send_ui":card["id"], "updated":card["updated"], "to":path}),
    );
    assert_eq!(answer["left_out"], json!(["shared diagram contents"]));
    state["#shown/nested#one/diagram-board#b"]["sent"] = json!({"board":"other","items":""});
    assert!(share::missing_board(Some(&state)));
    state["#shown/nested#one/diagram-board#b"]["sent"]["board"] = json!("flow");
    app.ask("update_ui", json!({"update_ui":"a", "state":state}));
    assert_eq!(listed()["missing_board"], false);
}

#[test]
fn sharing_strips_only_unusable_diagram_snapshots_from_the_archive() {
    let app = two_versions();
    let state = json!({
        "#shown/diagram-board#one": {"board":"flow","sent":{"board":"other","items":"private"}},
        "#shown/diagram-board#two": {"board":"flow","sent":{"board":"flow","items":123}},
        "#shown/diagram-board#three": {"sent":{"board":"old","items":"private"}},
        "#shown/diagram-board#four": {"board":"flow","sent":{"board":"flow","items":"kept"}},
        "#shown/other#one": {"board":"flow","sent":"unrelated"}
    });
    app.ask(
        "save_ui",
        json!({"save_ui":"a","name":"Plan","state":state}),
    );
    let card = app.ask("list_ui", json!({"list_ui":true}))["list"][0].clone();
    let to = app.dir.path().join("plan.simple");
    moonframe_providers::grant_save("shell/x#1", &to);
    let answer = app.ask(
        "send_ui",
        json!({"send_ui":card["id"],"updated":card["updated"],"to":to}),
    );
    assert_eq!(answer["left_out"], json!(["shared diagram contents"]));
    let actual = crate::copy::Copy::read(&to).unwrap().state.unwrap();
    let mut expected = state.clone();
    for id in ["one", "two", "three"] {
        expected[format!("#shown/diagram-board#{id}")]
            .as_object_mut()
            .unwrap()
            .remove("sent");
    }
    assert_eq!(actual, expected);
    assert_eq!(
        lock(&app.shared)
            .versions
            .saved("saved-1")
            .unwrap()
            .state
            .as_ref(),
        Some(&state)
    );
}

#[test]
fn an_interrupted_update_blocks_sharing_even_after_restart_until_retried() {
    let app = two_versions();
    app.ask(
        "save_ui",
        json!({"save_ui":"a","name":"Plan","state":state(1)}),
    );
    let card = || app.ask("list_ui", json!({"list_ui":true}))["list"][0].clone();
    let old = card();
    let to = app.dir.path().join("plan.simple");
    let send = |card: &Value| {
        moonframe_providers::grant_save("shell/x#1", &to);
        app.ask(
            "send_ui",
            json!({"send_ui":card["id"],"updated":card["updated"],"to":to}),
        )
    };
    assert_eq!(send(&old)["ok"], true);
    let original = fs::read(&to).unwrap();

    // Force the metadata rename to fail after main.luau has been replaced.
    let record = app.mods().join("saved-1/saved.json");
    let backup = app.dir.path().join("backup");
    fs::rename(&record, &backup).unwrap();
    fs::create_dir(&record).unwrap();
    app.file("window-1/main.luau", "later edits");
    let update = || app.ask("update_ui", json!({"update_ui":"a","state":state(2)}));
    assert_eq!(update()["ok"], false);
    assert_eq!(app.text("saved-1/main.luau"), "later edits");
    assert_eq!(send(&old)["ok"], false);
    fs::remove_dir(&record).unwrap();
    fs::rename(&backup, &record).unwrap();
    let restored = app.restored();
    lock(&app.shared).versions = restored;
    assert_eq!(send(&card())["ok"], false);
    assert_eq!(fs::read(&to).unwrap(), original);
    assert_eq!(update()["ok"], true);
    assert_eq!(send(&old)["ok"], false);
    assert_eq!(send(&card())["ok"], true);
    assert_eq!(crate::copy::Copy::read(&to).unwrap().state, Some(state(2)));
}

#[test]
fn a_rename_invalidates_the_open_share_dialog() {
    let app = two_versions();
    app.ask("save_ui", json!({"save_ui":"a","name":"Plan"}));
    let card = app.ask("list_ui", json!({"list_ui":true}))["list"][0].clone();
    let to = app.dir.path().join("plan.simple");
    let renamed = app.ask(
        "rename_ui",
        json!({"rename_ui":card["id"],"name":"Private"}),
    );
    assert_eq!(renamed["ok"], true);
    moonframe_providers::grant_save("shell/x#1", &to);
    let answer = app.ask(
        "send_ui",
        json!({"send_ui":card["id"],"updated":card["updated"],"to":to}),
    );
    assert_eq!(answer["ok"], false);
    assert!(!to.exists());
}

#[cfg(unix)]
#[test]
fn an_unreadable_components_folder_never_replaces_a_good_copy() {
    let app = two_versions();
    app.ask("save_ui", json!({"save_ui":"a","name":"Plan"}));
    let card = app.ask("list_ui", json!({"list_ui":true}))["list"][0].clone();
    let to = app.dir.path().join("plan.simple");
    fs::write(&to, "original").unwrap();
    let components = app.mods().join("saved-1/components");
    let elsewhere = app.dir.path().join("elsewhere");
    fs::rename(&components, &elsewhere).unwrap();
    // A linked directory is skipped wholesale, even for a privileged test user.
    std::os::unix::fs::symlink(&elsewhere, &components).unwrap();
    moonframe_providers::grant_save("shell/x#1", &to);
    let answer = app.ask(
        "send_ui",
        json!({"send_ui":card["id"],"updated":card["updated"],"to":to}),
    );
    assert_eq!(answer["ok"], false);
    assert_eq!(fs::read_to_string(&to).unwrap(), "original");
}
