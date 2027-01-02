use {
    super::{Edit, Shared, doc_id, names},
    moonframe_providers::{Event, Handle, Native, from_json, to_json},
    serde_json::{Value, json},
    std::{
        path::Path,
        sync::{
            Arc, Mutex,
            atomic::{AtomicU64, Ordering},
        },
        time::{Duration, Instant},
    },
};

mod editing;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Rig {
    host: Handle,
    shared: Shared,
    seen: Arc<Mutex<Vec<Event>>>,
}

fn rig(dir: &Path) -> Result<Rig, Box<dyn std::error::Error>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::clone(&seen);
    let settings = from_json(&json!({ "managers": ["shell"] }))?;
    let host = Handle::new(
        "shared",
        dir,
        settings,
        Arc::new(move |event| {
            if let Ok(mut seen) = events.lock() {
                seen.push(event);
            }
        }),
    );
    let mut shared = Shared::new(dir.join("shared"));
    shared.start(&host)?;
    Ok(Rig { host, shared, seen })
}

impl Rig {
    fn tell(&mut self, from: &str, message: Value) -> TestResult {
        self.shared.receive(&self.host, from, from_json(&message)?);
        Ok(())
    }

    /// Waits for the first event `pick` takes, of those seen since the last.
    fn wait<T>(
        &self,
        mut pick: impl FnMut(&Event) -> Option<T>,
    ) -> Result<T, Box<dyn std::error::Error>> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            let mut seen = self.seen.lock().map_err(|_| "poisoned")?;
            if let Some(at) = seen.iter().position(|event| pick(event).is_some()) {
                let found = pick(&seen[at]).ok_or("gone")?;
                seen.drain(..=at);
                return Ok(found);
            }
            drop(seen);
            std::thread::sleep(Duration::from_millis(2));
        }
        Err("nothing came".into())
    }

    fn published(&self) -> Result<Value, Box<dyn std::error::Error>> {
        self.wait(|event| match event {
            Event::Published { data, .. } => Some(to_json(data)),
            _ => None,
        })
    }

    /// What is published once all that was sent before is done. The sync
    /// thread works in order, so the publish with a mark sent now has it all,
    /// however slow the machine is.
    fn settled(&self) -> Result<Value, Box<dyn std::error::Error>> {
        static MARKS: AtomicU64 = AtomicU64::new(1);
        let mark = MARKS.fetch_add(1, Ordering::Relaxed);
        let edit = Edit::read(&from_json(
            &json!({ "doc": "mark", "set": ["n"], "value": mark }),
        )?)?;
        let syncer = self.shared.syncer.as_ref().ok_or("not started")?;
        syncer.edit(doc_id("settled", "mark")?, move |document| {
            if let Ok(document) = document {
                let _ = edit.apply(document);
            }
        })?;
        self.wait(|event| {
            let Event::Published { data, .. } = event else {
                return None;
            };
            let data = to_json(data);
            (data["settled"]["mark"]["n"] == mark).then_some(data)
        })
    }

    fn reply(&self, id: &str) -> Result<Value, Box<dyn std::error::Error>> {
        self.wait(|event| match event {
            Event::Sent { msg, .. } => {
                let msg = to_json(msg);
                (msg["reply"] == id).then_some(msg)
            },
            _ => None,
        })
    }
}

#[test]
fn a_mod_edits_its_document_and_reads_it_back() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut rig = rig(dir.path())?;
    assert_eq!(rig.published()?, json!({}));

    let stops = json!([
        { "title": "Lisbon", "done": false },
        { "title": "Seville", "done": false },
        { "title": "Granada", "done": false },
    ]);
    rig.tell(
        "trip",
        json!({ "doc": "plan", "set": ["stops"], "value": stops }),
    )?;
    rig.tell(
        "trip",
        json!({ "doc": "plan", "set": ["title"], "value": "Spain" }),
    )?;
    rig.tell(
        "trip",
        json!({ "doc": "plan", "move": ["stops"], "from": 3, "to": 1 }),
    )?;
    rig.tell(
        "trip",
        json!({ "doc": "plan", "insert": ["stops"], "at": 2, "value": { "title": "Cordoba" } }),
    )?;
    let plan = &rig.settled()?["trip"]["plan"];
    assert_eq!(plan["title"], "Spain");
    let titles: Vec<&str> = plan["stops"]
        .as_array()
        .ok_or("no stops")?
        .iter()
        .filter_map(|stop| stop["title"].as_str())
        .collect();
    assert_eq!(titles, ["Granada", "Cordoba", "Lisbon", "Seville"]);

    // A row named by its `_id` is the same row after it moved.
    let lisbon = plan["stops"][2]["_id"].as_str().ok_or("no _id")?.to_owned();
    rig.tell(
        "trip",
        json!({ "doc": "plan", "move": ["stops"], "from": 3, "to": 1 }),
    )?;
    rig.tell(
        "trip",
        json!({ "doc": "plan", "set": [lisbon, "done"], "value": true, "id": "tick" }),
    )?;
    assert_eq!(rig.reply("tick")?["ok"], true);
    let plan = &rig.settled()?["trip"]["plan"];
    assert_eq!(plan["stops"][0]["title"], "Lisbon");
    assert_eq!(plan["stops"][0]["done"], true);

    rig.tell("trip", json!({ "doc": "plan", "remove": ["stops", 1] }))?;
    rig.tell(
        "trip",
        json!({ "doc": "plan", "set": ["title"], "value": null }),
    )?;
    let plan = &rig.settled()?["trip"]["plan"];
    assert_eq!(plan["stops"].as_array().map(Vec::len), Some(3));
    assert!(plan.get("title").is_none());

    // Once removed, the row's `_id` names nothing.
    rig.tell(
        "trip",
        json!({ "doc": "plan", "set": [lisbon, "done"], "value": false, "id": "late" }),
    )?;
    let late = rig.reply("late")?;
    assert_eq!(late["ok"], false);
    assert!(late["error"].as_str().is_some_and(|e| e.contains("gone")));
    Ok(())
}

#[test]
fn a_mod_writes_only_its_own_documents() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut rig = rig(dir.path())?;
    rig.tell("trip", json!({ "doc": "plan", "set": ["n"], "value": 1 }))?;
    // A component the mod drew writes the mod's own.
    rig.tell(
        "trip/trip-map#map",
        json!({ "doc": "plan", "set": ["m"], "value": 2 }),
    )?;
    rig.tell("other", json!({ "doc": "plan", "set": ["n"], "value": 3 }))?;
    // An instance another mod mounted (`ui.mount { "trip", id = "x" }`)
    // keeps its own, and so does a chat's window anyone but the shell
    // mounted, which core names under its mounter.
    rig.tell("trip#x", json!({ "doc": "plan", "set": ["n"], "value": 4 }))?;
    rig.tell(
        "other/window-1#x",
        json!({ "doc": "plan", "set": ["o"], "value": 5, "id": "last-edit" }),
    )?;
    // The worker replies during the edit, then publishes the whole burst.
    assert_eq!(rig.reply("last-edit")?["ok"], true);
    let all = rig.published()?;
    assert_eq!(all["trip"]["plan"], json!({ "n": 1, "m": 2 }));
    assert_eq!(all["trip#x"]["plan"], json!({ "n": 4 }));
    assert_eq!(all["other"]["plan"], json!({ "n": 3, "o": 5 }));
    assert!(all.get("window-1").is_none(), "{all}");
    Ok(())
}

#[test]
fn what_cannot_be_done_is_answered() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut rig = rig(dir.path())?;
    let asks = [
        (
            "name",
            json!({ "doc": "Trip Plan", "set": ["a"], "value": 1 }),
        ),
        ("verb", json!({ "doc": "plan", "value": 1 })),
        ("kept", json!({ "doc": "plan", "set": ["_id"], "value": 1 })),
        (
            "missing",
            json!({ "doc": "plan", "set": ["no", "such"], "value": 1 }),
        ),
        ("into", json!({ "doc": "plan", "insert": [], "value": 1 })),
        (
            "far",
            json!({ "doc": "plan", "move": ["l"], "from": 1, "to": 2 }),
        ),
    ];
    rig.tell("trip", json!({ "doc": "plan", "set": ["l"], "value": [1] }))?;
    for (id, mut ask) in asks {
        ask["id"] = json!(id);
        rig.tell("trip", ask)?;
        let answer = rig.reply(id)?;
        assert_eq!(answer["ok"], false, "{id}: {answer}");
        assert!(answer["error"].is_string(), "{id}");
    }
    Ok(())
}

#[test]
fn a_refused_edit_changes_nothing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut rig = rig(dir.path())?;
    rig.tell(
        "trip",
        json!({ "doc": "plan", "set": ["stops"], "value": [{ "title": "Lisbon" }], "id": "made" }),
    )?;
    rig.reply("made")?;
    let plan = rig.settled()?["trip"]["plan"].clone();
    // A row copied from `app.shared` brings its `_id`: refused, and no row
    // is left half made.
    let copied = plan["stops"][0].clone();
    for (id, ask) in [
        (
            "copy",
            json!({ "doc": "plan", "insert": ["stops"], "value": copied, "id": "copy" }),
        ),
        (
            "nil",
            json!({ "doc": "plan", "insert": ["stops"], "value": { "deep": [1, null] }, "id": "nil" }),
        ),
        (
            "listnil",
            json!({ "doc": "plan", "set": ["stops", 1], "value": null, "id": "listnil" }),
        ),
    ] {
        rig.tell("trip", ask)?;
        assert_eq!(rig.reply(id)?["ok"], false, "{id}");
    }
    rig.tell(
        "trip",
        json!({ "doc": "plan", "set": ["n"], "value": 1, "id": "after" }),
    )?;
    rig.reply("after")?;
    let now = &rig.settled()?["trip"]["plan"];
    assert_eq!(now["stops"], plan["stops"]);
    Ok(())
}

#[test]
fn an_unreadable_document_is_answered() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut rig = rig(dir.path())?;
    let file = dir
        .path()
        .join("shared")
        .join(format!("{}.loro", doc_id("trip", "plan")?));
    std::fs::write(&file, b"not a document")?;
    rig.tell(
        "trip",
        json!({ "doc": "plan", "set": ["n"], "value": 1, "id": "broken" }),
    )?;
    let answer = rig.reply("broken")?;
    assert_eq!(answer["ok"], false);
    assert!(
        answer["error"]
            .as_str()
            .is_some_and(|e| e.contains("could not be read"))
    );
    // Its file is left for the user to recover, never replaced by an empty one.
    assert_eq!(std::fs::read(&file)?, b"not a document");
    Ok(())
}

#[test]
fn a_manager_forgets_a_mods_documents() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut rig = rig(dir.path())?;
    // As Simple shows a chat: its window mounted as `window-N#shown`.
    for (from, doc) in [
        ("window-1#shown", "plan"),
        ("window-1/chat-stage#stage", "notes"),
        ("window-2#shown", "plan"),
        ("window-10#shown", "plan"),
    ] {
        rig.tell(
            from,
            json!({ "doc": doc, "set": ["n"], "value": 1, "id": "made" }),
        )?;
        rig.reply("made")?;
    }
    rig.settled()?;
    // Only a manager may.
    rig.tell(
        "window-2",
        json!({ "forget": "window-1", "id": "not-yours" }),
    )?;
    assert_eq!(rig.reply("not-yours")?["ok"], false);

    // One not saved yet goes too.
    rig.tell(
        "window-1",
        json!({ "doc": "late", "set": ["n"], "value": 1 }),
    )?;
    rig.tell("shell", json!({ "forget": "window-1", "id": "gone" }))?;
    let gone = rig.reply("gone")?;
    assert_eq!(
        (gone["ok"].clone(), gone["removed"].clone()),
        (json!(true), json!(3))
    );
    let all = rig.settled()?;
    assert!(all.get("window-1").is_none(), "{all}");
    assert_eq!(all["window-2"]["plan"], json!({ "n": 1 }));
    assert_eq!(all["window-10"]["plan"], json!({ "n": 1 }));
    drop(rig);

    // Gone from disk too: a later launch doesn't bring them back.
    let again = self::rig(dir.path())?;
    let all = again.settled()?;
    assert!(
        all.get("window-1").is_none() && all.get("window-2").is_some(),
        "{all}"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_document_that_stays_on_disk_stays_shown() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir()?;
    let mut rig = rig(dir.path())?;
    rig.tell(
        "window-1",
        json!({ "doc": "plan", "set": ["n"], "value": 1, "id": "made" }),
    )?;
    rig.reply("made")?;
    rig.settled()?;
    // Files can't be removed from a folder that can't be written (unless
    // the tests run as root, which may remove anything).
    let folder = dir.path().join("shared");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555))?;
    if std::fs::write(folder.join("probe"), b"").is_ok() {
        // Root writes anyway: nothing to test.
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755))?;
        return Ok(());
    }
    rig.tell("shell", json!({ "forget": "window-1", "id": "gone" }))?;
    let gone = rig.reply("gone");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755))?;
    let gone = gone?;
    assert_eq!(gone["ok"], false, "{gone}");
    assert!(gone.get("removed").is_none(), "{gone}");
    rig.tell(
        "window-1",
        json!({ "doc": "plan", "set": ["m"], "value": 2 }),
    )?;
    assert_eq!(
        rig.settled()?["window-1"]["plan"],
        json!({ "n": 1, "m": 2 })
    );
    Ok(())
}

#[test]
fn saved_documents_come_back_as_the_app_starts() -> TestResult {
    let dir = tempfile::tempdir()?;
    {
        let mut rig = rig(dir.path())?;
        rig.tell(
            "window-1",
            json!({ "doc": "plan", "set": ["stops"], "value": ["Lisbon"], "id": "done" }),
        )?;
        rig.reply("done")?;
        rig.settled()?;
    }
    let rig = rig(dir.path())?;
    assert_eq!(
        rig.settled()?["window-1"]["plan"],
        json!({ "stops": ["Lisbon"] })
    );
    Ok(())
}

#[test]
fn any_mod_name_is_kept_safely_on_disk() -> TestResult {
    for owner in ["trip", "window-12", "acme:notes", "../../etc", "Été"] {
        let id = doc_id(owner, "plan")?;
        assert!(!id.as_str().contains('/'));
        assert_eq!(names(&id), Some((owner.to_owned(), "plan".to_owned())));
    }
    assert!(doc_id(&"x".repeat(65), "plan").is_err());
    Ok(())
}
