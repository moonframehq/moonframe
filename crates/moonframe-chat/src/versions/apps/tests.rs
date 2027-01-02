//! Exports with a packager that writes one file in place of an app, so what is
//! decided about them is tested on every system.

use {
    super::{make::Ended, *},
    crate::versions::{
        files::RECORD,
        tests::{App, state},
    },
    moonframe_export::Values,
    std::{
        fs,
        sync::{Mutex, mpsc},
        time::{Duration, Instant},
    },
};

type Hook = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Fake {
    /// Run as an image is made, and as it was put in place.
    making: Mutex<Option<Hook>>,
    placing: Mutex<Option<Hook>>,
    placed: Arc<Mutex<Option<Hook>>>,
    ended: Mutex<Option<Ended>>,
}

struct Tried(Digest);

struct Made {
    file: PathBuf,
    digest: Digest,
    placing: Mutex<Option<Hook>>,
    placed: Arc<Mutex<Option<Hook>>>,
}

fn run(hook: &Mutex<Option<Hook>>) {
    let hook = hook.lock().unwrap().take();
    if let Some(hook) = hook {
        hook();
    }
}

fn digest_of(text: &str) -> Digest {
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(file.path(), text).unwrap();
    moonframe_export::digest(file.path()).unwrap().unwrap()
}

/// What of a draft the approval is for.
fn content(draft: &Draft) -> Value {
    json!({
        "title": draft.options.look.title, "version": draft.options.look.version,
        "window": fs::read_to_string(draft.window().join("main.luau")).unwrap(),
        "seeded": matches!(draft.values(), Values::Saved(_)),
    })
}

impl Trial for Tried {
    fn digest(&self) -> Digest {
        self.0
    }

    fn exercised(&self) -> Vec<String> {
        vec!["text-area".to_owned()]
    }
}

impl make::Image for Made {
    fn digest(&self) -> Digest {
        self.digest
    }

    fn publish(&self, destination: &Path, grant: &Grant) -> Result<(), Stop> {
        run(&self.placing);
        match (moonframe_export::digest(destination)?, grant) {
            (None, Grant::New) => {},
            (Some(there), Grant::Replace(seen)) if there == *seen => {},
            _ => return Err(Stop::Changed),
        }
        fs::rename(&self.file, destination).map_err(|error| error.to_string())?;
        run(&self.placed);
        Ok(())
    }
}

impl Maker for Fake {
    fn player(&self) -> String {
        "1.2.3".to_owned()
    }

    fn icon(&self, _: &Path) -> Result<Vec<u8>, String> {
        Ok(b"png".to_vec())
    }

    fn try_out(&self, draft: &Draft, _: &Cancel, ended: Ended) -> Result<Box<dyn Trial>, Stop> {
        *self.ended.lock().unwrap() = Some(ended);
        Ok(Box::new(Tried(digest_of(&content(draft).to_string()))))
    }

    fn image(
        &self,
        draft: &Draft,
        (identity, build): (Identity, u64),
        approved: Digest,
        out: &Path,
        cancel: &Cancel,
    ) -> Result<Box<dyn make::Image>, Stop> {
        run(&self.making);
        if cancel.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        let mut content = content(draft);
        assert_eq!(digest_of(&content.to_string()), approved);
        content["identity"] = json!(identity);
        content["build"] = json!(build);
        let file = out.join("app.dmg");
        fs::write(&file, content.to_string()).unwrap();
        Ok(Box::new(Made {
            digest: moonframe_export::digest(&file)?.unwrap(),
            file,
            placing: Mutex::new(self.placing.lock().unwrap().take()),
            placed: Arc::clone(&self.placed),
        }))
    }
}

/// A chat's window saved as `saved-1`, and where its apps go.
struct Studio {
    app: App,
    fake: Arc<Fake>,
    out: tempfile::TempDir,
}

fn studio() -> Studio {
    let app = App::new();
    app.file("window-1/main.luau", "a plan");
    app.turn(&["Plan my half marathon"], 1);
    let saved = app.ask(
        "save_ui",
        json!({ "save_ui": "a", "name": "Runs", "state": state(3) }),
    );
    assert_eq!(saved["ok"], true, "{saved}");
    let fake = Arc::new(Fake::default());
    lock(&app.shared).versions.apps.maker = Some(Arc::clone(&fake) as Arc<dyn Maker>);
    Studio {
        app,
        fake,
        out: tempfile::tempdir().unwrap(),
    }
}

impl Studio {
    fn updated(&self, id: &str) -> String {
        let state = lock(&self.app.shared);
        state.versions.saved(id).unwrap().updated.to_string()
    }

    fn record(&self, id: &str) -> Exported {
        let state = lock(&self.app.shared);
        state.versions.saved(id).unwrap().app.clone().unwrap()
    }

    /// The same record as it is on disk.
    fn on_disk(&self, id: &str) -> Exported {
        let saved: Value = serde_json::from_str(&self.app.text(&format!("{id}/{RECORD}"))).unwrap();
        serde_json::from_value(saved["app"].clone()).unwrap()
    }

    fn live(&self, id: &str) -> Value {
        shared(&lock(&self.app.shared).versions)[id].clone()
    }

    fn options(&self, id: &str) -> Value {
        json!({
            "app_preview": id, "updated": self.updated(id), "title": "Runs", "version": "1.0",
            "icon": "activity", "color": "#2563eb", "picture": "/icon.png", "values": "built-in",
        })
    }

    /// Previews `id`, and returns what an export of it must name.
    fn preview(&self, id: &str) -> String {
        let done = self.app.ask("app_preview", self.options(id));
        assert_eq!(done["ok"], true, "{done}");
        let live = self.live(id);
        assert_eq!(live["phase"], "ready", "{live}");
        live["approval"].as_str().unwrap().to_owned()
    }

    /// Waits until `phase` is over. The real player takes its time.
    fn over(&self, id: &str, phase: &str) {
        let until = Instant::now() + Duration::from_secs(300);
        while self.live(id)["phase"] == phase {
            assert!(Instant::now() < until, "{phase} does not end");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn to(&self, name: &str) -> PathBuf {
        let to = self.out.path().join(name);
        moonframe_providers::grant_save("shell/x#1", &to);
        to
    }

    fn export(&self, id: &str, name: &str, also: &Value) -> Value {
        let approval = self.preview(id);
        let to = self.to(name);
        let mut ask = json!({ "app_export": id, "approval": approval, "to": to });
        if also == "new" {
            ask["as_new"] = json!(true);
        }
        let done = self.app.ask("app_export", ask);
        assert_eq!(done["ok"], true, "{done}");
        self.live(id)
    }

    fn image(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.out.path().join(name)).unwrap()).unwrap()
    }

    /// What is beside the images.
    fn files(&self) -> Vec<String> {
        let entries = fs::read_dir(self.out.path()).unwrap();
        let name = |entry: std::io::Result<fs::DirEntry>| entry.unwrap().file_name();
        let mut names: Vec<String> = entries
            .map(|entry| name(entry).into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn ids(&self) -> Vec<String> {
        let state = lock(&self.app.shared);
        let saved = state.versions.saved.iter();
        saved.map(|saved| saved.id.clone()).collect()
    }

    /// From here nothing more is written, as if the app was killed.
    fn killed(&self) -> Hook {
        let shared = Arc::clone(&self.app.shared);
        Box::new(move || lock(&shared).detached = true)
    }

    /// The next launch.
    fn relaunch(&self) {
        let mut versions = self.app.restored();
        versions.apps.maker = Some(Arc::clone(&self.fake) as Arc<dyn Maker>);
        let mut state = lock(&self.app.shared);
        state.versions = versions;
        state.detached = false;
        drop(state);
        ledger::recover(&self.app.shared);
    }
}

#[test]
fn what_was_previewed_is_exported_and_noted() {
    let studio = studio();
    let id = "saved-1";
    let review = studio.app.ask(
        "app_review",
        json!({ "app_review": id, "updated": studio.updated(id) }),
    );
    assert_eq!(
        (&review["title"], &review["build"]),
        (&json!("Runs"), &json!(1))
    );
    assert_eq!(review["parts"][0]["name"], "The window");
    assert!(
        review["parts"][0]["text"]
            .as_str()
            .unwrap()
            .contains("\"ticked\": 3")
    );

    let live = studio.export(id, "Runs", &Value::Null);
    assert_eq!(
        (&live["phase"], &live["build"]),
        (&json!("done"), &json!(1))
    );
    // Nothing else is left beside it, and the name has its ending.
    assert_eq!(studio.files(), ["Runs.dmg"]);
    let image = studio.image("Runs.dmg");
    assert_eq!(
        (&image["window"], &image["seeded"]),
        (&json!("a plan"), &json!(false))
    );
    let record = studio.on_disk(id);
    assert_eq!(record, studio.record(id));
    assert_eq!(image["identity"], json!(record.identity));
    assert!(record.pending().is_none() && record.published.is_some());

    // Who it is stays here as the UI is shared.
    let path = studio.app.dir.path().join("runs.simple");
    moonframe_providers::grant_save("shell/x#1", &path);
    let sent = studio.app.ask(
        "send_ui",
        json!({ "send_ui": id, "updated": studio.updated(id), "to": path }),
    );
    assert_eq!(sent["ok"], true, "{sent}");
    let copy = crate::copy::Copy::read(&path).unwrap();
    assert!(!format!("{copy:?}").contains(&record.identity.to_string()));
}

#[test]
fn saved_values_go_only_when_chosen() {
    let studio = studio();
    let mut options = studio.options("saved-1");
    options["values"] = json!("saved");
    studio.app.ask("app_preview", options.clone());
    let seeded = |studio: &Studio| {
        let state = lock(&studio.app.shared);
        let Phase::Ready(ready) = &state.versions.apps.live["saved-1"].phase else {
            panic!("nothing is ready");
        };
        matches!(ready.draft.values(), Values::Saved(_))
    };
    assert!(seeded(&studio));
    studio.preview("saved-1");
    assert!(!seeded(&studio));

    // A board is a chat's, also with a picture of what it held.
    let held = json!({ "board": "b1", "sent": { "board": "b1", "items": "[]" } });
    lock(&studio.app.shared).versions.saved[0].state =
        Some(json!({ "#shown": {}, "#shown/diagram-board#plan": held }));
    studio.app.ask("app_preview", options);
    let live = studio.live("saved-1");
    assert_eq!(live["phase"], "problems", "{live}");
    assert!(live["problems"][0]["fix"].is_string());
    studio.preview("saved-1");
}

#[test]
fn a_review_tells_of_the_values_it_does_not_list() {
    let saved = |parts: usize| {
        let state = (0..parts).map(|part| (format!("#shown/part-{part}"), json!(part)));
        Saved {
            state: Some(Value::Object(state.collect())),
            ..Saved::default()
        }
    };
    let (listed, more) = parts(&saved(MAX_PARTS));
    assert_eq!((listed.len(), more), (MAX_PARTS, 0));
    let (listed, more) = parts(&saved(MAX_PARTS + 3));
    assert_eq!((listed.len(), more), (MAX_PARTS, 3));
    assert_eq!(parts(&Saved::default()), (Vec::new(), 0));
}

#[test]
fn only_what_the_last_preview_showed_can_be_exported() {
    let studio = studio();
    let old = studio.preview("saved-1");
    let now = studio.preview("saved-1");
    let to = studio.to("Runs.dmg");
    let export =
        |approval: &str| json!({ "app_export": "saved-1", "approval": approval, "to": to.clone() });
    let refused = |approval: &str| {
        moonframe_providers::grant_save("shell/x#1", &to);
        let said = studio.app.tell("app_export", &export(approval));
        assert!(said.unwrap_err().contains("Preview it again"));
    };
    refused(&old);
    refused("");
    // The sheet closes the preview as a choice changes.
    studio
        .app
        .ask("app_cancel", json!({ "app_cancel": "saved-1" }));
    assert!(studio.live("saved-1").is_null());
    refused(&now);

    // The UI itself changed since.
    let approval = studio.preview("saved-1");
    studio.app.ask(
        "rename_ui",
        json!({ "rename_ui": "saved-1", "name": "Races" }),
    );
    moonframe_providers::grant_save("shell/x#1", &to);
    studio.app.ask("app_export", export(&approval));
    let live = studio.live("saved-1");
    assert!(
        live["error"].as_str().unwrap().contains("changed"),
        "{live}"
    );
    assert!(studio.files().is_empty());
}

#[test]
fn a_place_nobody_picked_is_refused() {
    let studio = studio();
    let approval = studio.preview("saved-1");
    let to = studio.out.path().join("Runs.dmg");
    let ask = json!({ "app_export": "saved-1", "approval": approval, "to": to });
    assert!(studio.app.tell("app_export", &ask).is_err());
    assert_eq!(studio.live("saved-1")["phase"], "ready");
}

#[test]
fn two_exports_at_once_never_share_a_build_or_a_file() {
    let studio = studio();
    studio.preview("saved-1");
    let (told, making) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    *studio.fake.making.lock().unwrap() = Some(Box::new(move || {
        told.send(()).unwrap();
        wait.recv().unwrap();
    }));
    let approval = studio.live("saved-1")["approval"].clone();
    let to = studio.to("Runs.dmg");
    let ask = json!({ "app_export": "saved-1", "approval": approval, "to": to });
    studio.app.tell("app_export", &ask).unwrap();
    making.recv_timeout(Duration::from_secs(20)).unwrap();
    // While the first is made, the same UI is neither exported nor tried.
    moonframe_providers::grant_save("shell/x#1", &to);
    assert!(studio.app.tell("app_export", &ask).is_err());
    let again = studio.app.tell("app_preview", &studio.options("saved-1"));
    assert!(again.unwrap_err().contains("being exported"));
    assert!(studio.live("saved-1")["unsure"].is_null());
    // Something else is put where it goes: that file stays.
    fs::write(&to, "another app").unwrap();
    go.send(()).unwrap();
    studio.over("saved-1", "exporting");
    let live = studio.live("saved-1");
    assert_eq!(live["error"], CHANGED, "{live}");
    assert_eq!(fs::read_to_string(&to).unwrap(), "another app");
    assert_eq!(studio.files(), ["Runs.dmg"]);
    // Its build is gone for good.
    let record = studio.on_disk("saved-1");
    assert!(record.pending().is_none() && record.published.is_none());
    assert_eq!(record.next_build(), 2);
    // Picked again, the user agreed to replace it.
    let live = studio.export("saved-1", "Runs.dmg", &Value::Null);
    assert_eq!(live["build"], 2, "{live}");
}

#[test]
fn a_cancelled_export_leaves_nothing_and_can_be_made_again() {
    let studio = studio();
    let shared = Arc::clone(&studio.app.shared);
    *studio.fake.making.lock().unwrap() = Some(Box::new(move || {
        let state = lock(&shared);
        state.versions.apps.live["saved-1"].cancel.cancel();
    }));
    let live = studio.export("saved-1", "Runs.dmg", &Value::Null);
    assert_eq!(live["phase"], "ready", "{live}");
    assert!(live["error"].is_null(), "{live}");
    assert!(studio.files().is_empty());
    assert!(studio.on_disk("saved-1").pending().is_none());
    // The same approval does, without another preview.
    let to = studio.to("Runs.dmg");
    let ask = json!({ "app_export": "saved-1", "approval": live["approval"], "to": to });
    studio.app.ask("app_export", ask);
    assert_eq!(studio.live("saved-1")["build"], 2);
}

#[test]
fn a_destination_out_of_reach_waits_for_the_user() {
    let studio = studio();
    let folder = studio.out.path().join("disk");
    fs::create_dir(&folder).unwrap();
    let away = studio.out.path().join("away");
    let (from, to) = (folder.clone(), away.clone());
    *studio.fake.placing.lock().unwrap() = Some(Box::new(move || fs::rename(from, to).unwrap()));
    studio.export("saved-1", "disk/Runs.dmg", &Value::Null);
    let live = studio.live("saved-1");
    assert_eq!(live["unsure"]["build"], 1, "{live}");
    assert!(studio.record("saved-1").pending().is_some());

    let settle = |retire: bool| {
        let ask = json!({ "app_settle": "saved-1", "retire": retire });
        studio.app.ask("app_settle", ask)
    };
    assert_eq!(settle(false)["found"], "unknown");
    // No other export starts while nobody knows.
    let blocked = studio.export("saved-1", "Other.dmg", &Value::Null);
    assert!(blocked["error"].is_string(), "{blocked}");
    // The disk is back without it, and what is there is not touched.
    fs::rename(&away, &folder).unwrap();
    fs::write(folder.join("Runs.dmg"), "another app").unwrap();
    assert_eq!(settle(false)["found"], "other");
    assert!(studio.record("saved-1").pending().is_some());
    assert_eq!(settle(true)["found"], "other");
    assert!(studio.on_disk("saved-1").pending().is_none());
    assert!(studio.live("saved-1")["unsure"].is_null());
    assert_eq!(
        fs::read_to_string(folder.join("Runs.dmg")).unwrap(),
        "another app"
    );
}

#[test]
fn one_killed_right_after_the_image_is_in_place_is_done_at_the_next_launch() {
    let studio = studio();
    *studio.fake.placed.lock().unwrap() = Some(studio.killed());
    studio.export("saved-1", "Runs.dmg", &Value::Null);
    let pending = studio.on_disk("saved-1");
    assert!(matches!(
        pending.pending(),
        Some(record::Pending::Verified(_))
    ));
    let image = fs::read(studio.out.path().join("Runs.dmg")).unwrap();

    studio.relaunch();
    let record = studio.on_disk("saved-1");
    assert!(record.pending().is_none());
    let published = record.published.unwrap();
    assert_eq!(published.verified.reservation.build, 1);
    assert_eq!(record.identity, pending.identity);
    assert_eq!(fs::read(studio.out.path().join("Runs.dmg")).unwrap(), image);
    assert_eq!(
        studio.export("saved-1", "Runs.dmg", &Value::Null)["build"],
        2
    );
}

#[test]
fn one_killed_before_its_image_was_made_is_let_go_at_the_next_launch() {
    let studio = studio();
    *studio.fake.making.lock().unwrap() = Some(studio.killed());
    studio.export("saved-1", "Runs.dmg", &Value::Null);
    let record = studio.on_disk("saved-1");
    let Some(record::Pending::Reserved(reservation)) = record.pending() else {
        panic!("{record:?}");
    };
    // What a kill leaves beside it.
    let staging = reservation.staging().unwrap();
    fs::create_dir_all(staging.join("half")).unwrap();
    studio.relaunch();
    assert!(studio.files().is_empty());
    let record = studio.on_disk("saved-1");
    assert!(record.pending().is_none() && record.published.is_none());
    assert_eq!(record.next_build(), 2);
}

#[test]
fn a_rename_keeps_who_the_app_is_and_a_new_ui_is_another() {
    let studio = studio();
    studio.export("saved-1", "Runs.dmg", &Value::Null);
    let identity = studio.record("saved-1").identity;
    studio.app.ask(
        "rename_ui",
        json!({ "rename_ui": "saved-1", "name": "Races" }),
    );
    let live = studio.export("saved-1", "Races.dmg", &Value::Null);
    assert_eq!(live["build"], 2, "{live}");
    assert_eq!(studio.image("Races.dmg")["identity"], json!(identity));
    // The next one may get the same folder name.
    studio
        .app
        .ask("delete_ui", json!({ "delete_ui": "saved-1" }));
    studio
        .app
        .ask("save_ui", json!({ "save_ui": "a", "name": "Runs" }));
    let id = studio.ids().remove(0);
    let live = studio.export(&id, "New.dmg", &Value::Null);
    assert_eq!(live["build"], 1, "{live}");
    assert_ne!(studio.image("New.dmg")["identity"], json!(identity));
}

#[test]
fn a_new_app_has_updates_of_its_own() {
    let studio = studio();
    studio.export("saved-1", "Runs.dmg", &Value::Null);
    let first = studio.record("saved-1");
    studio.export("saved-1", "Other.dmg", &json!("new"));
    let ids = studio.ids();
    let other = ids.iter().find(|id| *id != "saved-1").unwrap();
    assert_eq!(studio.record("saved-1"), first);
    let new = studio.on_disk(other);
    assert_ne!(new.identity, first.identity);
    assert_eq!(studio.image("Other.dmg")["identity"], json!(new.identity));
    assert_eq!(studio.image("Other.dmg")["build"], 1);
    assert_eq!(studio.app.text(&format!("{other}/main.luau")), "a plan");

    // One that came to nothing leaves no saved UI behind.
    let shared = Arc::clone(&studio.app.shared);
    *studio.fake.making.lock().unwrap() = Some(Box::new(move || {
        let state = lock(&shared);
        state.versions.apps.live["saved-1"].cancel.cancel();
    }));
    studio.export("saved-1", "Third.dmg", &json!("new"));
    assert_eq!(studio.ids(), ids);
    assert!(!studio.out.path().join("Third.dmg").exists());
}

#[test]
fn an_edit_waits_while_the_image_is_put_in_place() {
    let studio = studio();
    let shared = Arc::clone(&studio.app.shared);
    let (told, renamed) = mpsc::channel();
    *studio.fake.placing.lock().unwrap() = Some(Box::new(move || {
        let again = Arc::clone(&shared);
        thread::spawn(move || {
            crate::versions::rename(&again, "saved-1", "Races".to_owned()).unwrap();
            told.send(()).unwrap();
        });
        thread::sleep(Duration::from_millis(100));
        assert_eq!(
            lock(&shared).versions.saved("saved-1").unwrap().name,
            "Runs"
        );
    }));
    let live = studio.export("saved-1", "Runs.dmg", &Value::Null);
    assert_eq!(live["phase"], "done", "{live}");
    renamed.recv_timeout(Duration::from_secs(20)).unwrap();
    let record = studio.on_disk("saved-1");
    assert!(record.published.is_some(), "{record:?}");
    assert_eq!(studio.record("saved-1"), record);
}

#[test]
fn a_preview_closed_by_the_user_stays_approved_and_one_that_failed_does_not() {
    let studio = studio();
    studio.preview("saved-1");
    studio.fake.ended.lock().unwrap().take().unwrap()(None);
    let live = studio.live("saved-1");
    assert_eq!(
        (&live["phase"], &live["open"]),
        (&json!("ready"), &json!(false))
    );
    studio.preview("saved-1");
    studio.fake.ended.lock().unwrap().take().unwrap()(Some("it ran out of memory".to_owned()));
    let live = studio.live("saved-1");
    assert_eq!(live["phase"], "failed");
    assert!(live["error"].as_str().unwrap().contains("out of memory"));
}

#[test]
fn a_name_or_version_that_cannot_be_is_refused() {
    let studio = studio();
    let check = |title: &str, version: &str| {
        let ask = json!({ "app_title": title, "version": version });
        let said = studio.app.ask("app_title", ask);
        (
            said["problem"].is_string(),
            said["version_problem"].is_string(),
        )
    };
    assert_eq!(check("Runs", "1.2.3"), (false, false));
    assert_eq!(check(" ", "1.2.3.4"), (true, true));
    assert_eq!(check("a/b", "1..2"), (true, true));
    assert_eq!(check("Runs", "one"), (false, true));
    for (key, value) in [("title", "a/b"), ("version", "1.x"), ("values", "all")] {
        let mut options = studio.options("saved-1");
        options[key] = json!(value);
        assert!(studio.app.tell("app_preview", &options).is_err(), "{key}");
    }
    assert!(studio.live("saved-1").is_null());
}

#[test]
fn only_the_shell_and_only_with_a_player() {
    let studio = studio();
    let (host, _) = crate::tests::host("{}", studio.out.path());
    let ask = studio.options("saved-1");
    let said = work(
        &studio.app.shared,
        &host,
        ("window-1", "window-1"),
        "app_preview",
        &ask,
    );
    assert!(said.is_err());
    lock(&studio.app.shared).versions.apps.maker = None;
    assert!(shared(&lock(&studio.app.shared).versions).is_null());
    assert!(studio.app.tell("app_preview", &ask).is_err());
}

/// The player this app would come with, but for the preview's window.
#[cfg(target_os = "macos")]
struct Unseen(Packager);

#[cfg(target_os = "macos")]
impl Maker for Unseen {
    fn player(&self) -> String {
        self.0.player()
    }

    fn icon(&self, _: &Path) -> Result<Vec<u8>, String> {
        let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icon.png");
        fs::read(icon).map_err(|error| error.to_string())
    }

    fn try_out(&self, draft: &Draft, cancel: &Cancel, _: Ended) -> Result<Box<dyn Trial>, Stop> {
        let staged = self.0.staged(draft, (Identity::random(), 1), cancel)?;
        make::check(&staged, cancel)?;
        Ok(Box::new(Tried(staged.digest())))
    }

    fn image(
        &self,
        draft: &Draft,
        app: (Identity, u64),
        approved: Digest,
        out: &Path,
        cancel: &Cancel,
    ) -> Result<Box<dyn make::Image>, Stop> {
        self.0.image(draft, app, approved, out, cancel)
    }
}

/// An image of the real player, its checks included: `just player-kit DIR`,
/// then `MOONFRAME_PLAYER_KIT=DIR cargo test -p moonframe-chat real_player --
/// --ignored`.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires MOONFRAME_PLAYER_KIT"]
fn a_ui_is_exported_with_the_real_player() {
    const WINDOW: &str = r#"return mod {
    init = function(previous) return previous or { ticked = 0 } end,
    update = function(state) state.ticked += 1 end,
    view = function(state) return ui.button { `Ticked {state.ticked}`, msg = "tick" } end,
}"#;
    let studio = studio();
    studio.app.file("saved-1/main.luau", WINDOW);
    lock(&studio.app.shared).versions.apps.maker =
        Some(Arc::new(Unseen(Packager::find().unwrap())));
    for build in 1..=2 {
        let options = studio.options("saved-1");
        studio.app.tell("app_preview", &options).unwrap();
        studio.over("saved-1", "trying");
        let approval = studio.live("saved-1")["approval"].clone();
        let to = studio.to("Runs.dmg");
        let ask = json!({ "app_export": "saved-1", "approval": approval, "to": to });
        studio.app.tell("app_export", &ask).unwrap();
        studio.over("saved-1", "exporting");
        let live = studio.live("saved-1");
        assert_eq!(
            (&live["phase"], &live["build"]),
            (&json!("done"), &json!(build)),
            "{live}"
        );
        assert_eq!(studio.files(), ["Runs.dmg"]);
    }
    let out = std::process::Command::new("hdiutil")
        .arg("verify")
        .arg(studio.out.path().join("Runs.dmg"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let record = studio.on_disk("saved-1");
    assert!(record.pending().is_none() && record.published.is_some());
}
