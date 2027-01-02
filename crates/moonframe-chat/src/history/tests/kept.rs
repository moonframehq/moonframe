//! The database itself: what a search finds, what goes for being old, and
//! what Claude recorded.

use {
    super::*,
    crate::history::{
        claude,
        pages::{Now, Place},
        retention::Keep,
        said::Said,
        worker::Worker,
    },
    std::collections::HashSet,
};

const DAY: u64 = 24 * 60 * 60 * 1000;
const NOW: u64 = 1_800_000_000_000;

fn db(dir: &Path) -> Db {
    Db::open(&dir.join("chats.sqlite")).unwrap()
}

fn say(db: &Db, id: &str, at: u64, said: &[&str]) {
    db.save(&said_by(id, at, said), at).unwrap();
}

fn said_by(id: &str, at: u64, said: &[&str]) -> Words {
    let said = said
        .iter()
        .enumerate()
        .map(|(n, text)| match n % 2 {
            0 => Said::user((*text).to_owned()),
            _ => Said::agent((*text).to_owned()),
        })
        .collect();
    Words {
        record: Record {
            id: id.to_owned(),
            owner: "shell".to_owned(),
            agent: "claude".to_owned(),
            cwd: "/".to_owned(),
            folder: None,
            host: None,
            created: at,
            session: None,
            thread_id: None,
            favorite: false,
            asleep: false,
            old: false,
            unbriefed: false,
        },
        said,
        title: None,
        when: When::Finished,
        seen: true,
    }
}

fn find(db: &Db, text: &str) -> Vec<(String, String)> {
    let now = Now {
        time: NOW,
        working: &HashSet::new(),
    };
    let found = db.search(text, (Place::All, None), None, 50, &now).unwrap();
    let hits = found["hits"].as_array().unwrap().iter();
    hits.map(|hit| {
        let text = |key: &str| hit[key].as_str().unwrap_or_default().to_owned();
        let around = format!("{}[{}]{}", text("before"), text("found"), text("after"));
        (text("chat"), around)
    })
    .collect()
}

#[test]
fn a_search_reads_words_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let db = db(dir.path());
    say(&db, "old", NOW - 5, &[
        "Plan a trip",
        "To the café in Zürich,\n  then home.",
    ]);
    say(&db, "new", NOW, &[
        "What is OR in SQL?",
        "An operator: a OR b.",
    ]);
    let ids =
        |text: &str| -> Vec<String> { find(&db, text).into_iter().map(|hit| hit.0).collect() };
    assert_eq!(find(&db, "cafe zur"), [(
        "old".to_owned(),
        "To the [café] in Zürich, then home.".to_owned()
    )]);
    // The last word may be cut short, the others not.
    assert_eq!(ids("zur caf"), Vec::<String>::new());
    // Newest first, and words from anywhere in the chat.
    assert_eq!(ids("a"), ["new", "old"]);
    assert_eq!(ids("plan home"), ["old"]);
    // Each would be an operator, a column or an error to FTS.
    for text in ["OR", "a OR", "text:or", "\"or", "or*", "(or", "NOT or"] {
        let hits = ids(text);
        assert!(
            hits.iter().all(|id| id == "new" || text == "a OR"),
            "{text}: {hits:?}"
        );
    }
    assert_eq!(ids("OR"), ["new"]);
    for text in ["", " ", "\"", "* - ^", "'; DROP TABLE chats; --"] {
        assert_eq!(ids(text), Vec::<String>::new(), "{text}");
    }
    // Said again longer, only the new words are found.
    say(&db, "old", NOW, &[
        "Plan a trip",
        "To the café in Zürich,\n  then home.",
        "Not Bern",
    ]);
    assert_eq!(ids("bern"), ["old"]);
    db.delete(1).unwrap();
    db.purge().unwrap();
    assert_eq!(ids("bern"), Vec::<String>::new());
    assert_eq!(db.messages(1).unwrap(), []);
}

fn old(db: &Db, keep: Keep, now: u64) -> Vec<String> {
    let old = db.old(keep, now, &HashSet::new()).unwrap();
    old.into_iter().map(|(_, id)| id).collect()
}

#[test]
fn favorites_and_filed_chats_stay_unless_told_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    let db = db(dir.path());
    for id in ["plain", "favorite", "filed"] {
        say(&db, id, NOW - 31 * DAY, &["Hi"]);
    }
    say(&db, "recent", NOW - 29 * DAY, &["Hi"]);
    db.favorite("shell", "favorite", true, NOW).unwrap();
    let folder = db.new_folder("Kept").unwrap();
    db.file("shell", "filed", Some(folder), NOW).unwrap();
    let keep = |days, favorites, filed| Keep {
        days,
        favorites,
        filed,
    };
    assert_eq!(
        db.keep().unwrap(),
        keep(0, true, true),
        "for good by default"
    );
    assert_eq!(old(&db, keep(0, false, false), NOW), Vec::<String>::new());
    assert_eq!(old(&db, keep(30, true, true), NOW), ["plain"]);
    assert_eq!(old(&db, keep(30, false, true), NOW), ["plain", "favorite"]);
    assert_eq!(old(&db, keep(30, true, false), NOW), ["plain", "filed"]);
    assert_eq!(old(&db, keep(90, false, false), NOW), Vec::<String>::new());
    // A chat that went on is not old.
    say(&db, "plain", NOW, &["Hi", "Hello"]);
    assert_eq!(old(&db, keep(30, true, true), NOW), Vec::<String>::new());
}

#[test]
fn a_clock_that_jumped_deletes_nothing_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let db = db(dir.path());
    let keep = Keep {
        days: 30,
        favorites: true,
        filed: true,
    };
    say(&db, "a", NOW, &["Hi"]);
    db.set_keep(keep, NOW).unwrap();
    assert!(db.settled(NOW + 20 * DAY).unwrap());
    // Years ahead at once: not believed until it is so a second time.
    assert!(!db.settled(NOW + 900 * DAY).unwrap());
    assert!(db.settled(NOW + 901 * DAY).unwrap());
    // Back to where it was, all is well at once.
    assert!(db.settled(NOW + DAY).unwrap());
    // A chat from when the clock had lost the date is as new as the last one.
    say(&db, "b", 5, &["Hi"]);
    assert_eq!(old(&db, keep, NOW + 29 * DAY), Vec::<String>::new());
    assert_eq!(old(&db, keep, NOW + 31 * DAY), ["a", "b"]);
}

#[test]
fn a_database_from_a_later_version_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chats.sqlite");
    db(dir.path())
        .sqlite
        .pragma_update(None, "user_version", 99)
        .unwrap();
    assert!(Db::open(&path).is_err());
}

#[cfg(unix)]
#[test]
fn only_the_user_may_read_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let db = db(dir.path());
    say(&db, "a", NOW, &["Hi"]);
    for file in std::fs::read_dir(dir.path()).unwrap() {
        let mode = file.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
    }
}

#[test]
fn claudes_record_gives_what_was_said_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.jsonl");
    let framed = moonframe_chat_view::frame("Build a window", "Plan a trip");
    let note = "<system-reminder>secret</system-reminder>";
    let line =
        |kind: &str, content: Value| json!({ "type": kind, "message": { "content": content } });
    let mut meta = line("user", json!("a skill"));
    meta["isMeta"] = json!(true);
    let mut helper = line("assistant", json!("a helper"));
    helper["isSidechain"] = json!(true);
    let lines = [
        line("user", json!(format!("{note}{framed}"))),
        meta,
        helper,
        line(
            "assistant",
            json!([
                { "type": "thinking", "thinking": "hm" },
                { "type": "text", "text": "Where to?" },
                { "type": "tool_use", "name": "Bash", "input": {} },
            ]),
        ),
        line(
            "user",
            json!([{ "type": "tool_result", "content": "output" }]),
        ),
        json!({ "type": "summary", "summary": "x" }),
    ];
    let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
    std::fs::write(&path, lines.join("\n") + "\n{ cut").unwrap();
    let (said, last) = claude::read(&path, || false).unwrap();
    assert_eq!(said, [
        Said::user("Plan a trip".to_owned()),
        Said::agent("Where to?".to_owned())
    ]);
    assert!(last > 0);
    assert!(
        claude::read(&path, || true).is_none(),
        "stops as the app closes"
    );

    // Taken in, the chat is as old as its last word, and not unread.
    let db = db(dir.path());
    let record = Record {
        id: "a".to_owned(),
        owner: "shell".to_owned(),
        agent: "claude".to_owned(),
        cwd: "/".to_owned(),
        folder: None,
        host: None,
        created: NOW - DAY,
        session: Some("s".to_owned()),
        thread_id: None,
        favorite: false,
        asleep: false,
        old: true,
        unbriefed: false,
    };
    assert!(db.record(&record, NOW).unwrap());
    assert!(!db.record(&record, NOW).unwrap(), "nothing changed");
    assert!(db.take(1, &said, NOW).unwrap());
    assert!(!db.take(1, &said, NOW).unwrap(), "only once");
    let now = Now {
        time: NOW,
        working: &HashSet::new(),
    };
    let page = db.page((Place::All, None), None, 10, &now).unwrap();
    let row = &page["rows"][0];
    assert_eq!(
        (&row["title"], &row["unread"]),
        (&json!("Plan a trip"), &json!(false))
    );
    assert_eq!(row["updated"], NOW);
}

/// Each way a chat loses what kept it, with a limit it is years past.
#[test]
fn a_chat_no_longer_kept_gets_the_whole_time_again() {
    type Way = fn(&Db, i64);
    let unmark: Way = |db, _| db.favorite("shell", "a", false, NOW).unwrap();
    let unmark_loaded: Way = |db, _| {
        let mut words = said_by("a", NOW, &[]);
        words.record.favorite = false;
        assert!(db.record(&words.record, NOW).unwrap());
    };
    let take_out: Way = |db, _| db.file("shell", "a", None, NOW).unwrap();
    let no_folder: Way = |db, folder| db.delete_folder(folder, NOW).unwrap();
    let keep = |favorites, filed| Keep {
        days: 30,
        favorites,
        filed,
    };
    let both = keep(true, true);
    // The way, whether it is a favorite and in a folder, what is kept, and
    // whether it had been kept until now and no longer is.
    for (name, way, favorite, filed, keep, released) in [
        ("unmark", unmark, true, false, both, true),
        ("unmark loaded", unmark_loaded, true, false, both, true),
        ("take out", take_out, false, true, both, true),
        ("no folder", no_folder, false, true, both, true),
        // Not kept for that: it goes as old as it is.
        (
            "unmark, not kept",
            unmark,
            true,
            false,
            keep(false, true),
            false,
        ),
        (
            "take out, not kept",
            take_out,
            false,
            true,
            keep(true, false),
            false,
        ),
        (
            "no folder, not kept",
            no_folder,
            false,
            true,
            keep(true, false),
            false,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let db = db(dir.path());
        say(&db, "a", NOW - 900 * DAY, &["Hi"]);
        let folder = db.new_folder("Kept").unwrap();
        db.favorite("shell", "a", favorite, NOW).unwrap();
        if filed {
            db.file("shell", "a", Some(folder), NOW).unwrap();
        }
        db.set_keep(keep, NOW).unwrap();
        way(&db, folder);
        let gone_after = |days| !old(&db, keep, NOW + days * DAY).is_empty();
        assert_eq!(gone_after(0), !released, "{name}");
        assert_eq!(gone_after(29), !released, "{name}");
        assert!(gone_after(31), "{name}: it does go in the end");
        let updated = db.one("SELECT updated FROM chats", [], |row| row.get::<_, i64>(0));
        assert_eq!(updated.unwrap(), Some((NOW - 900 * DAY) as i64), "{name}");
    }
    // Still kept for the other reason, its age stays what it was.
    let dir = tempfile::tempdir().unwrap();
    let db = db(dir.path());
    say(&db, "a", NOW - 900 * DAY, &["Hi"]);
    let folder = db.new_folder("Kept").unwrap();
    db.favorite("shell", "a", true, NOW).unwrap();
    db.file("shell", "a", Some(folder), NOW).unwrap();
    db.set_keep(both, NOW).unwrap();
    db.delete_folder(folder, NOW).unwrap();
    assert_eq!(old(&db, both, NOW + 900 * DAY), Vec::<String>::new());
    assert_eq!(old(&db, keep(false, true), NOW), ["a"]);
}

/// The database's thread, without the thread.
fn worker(dir: &Path) -> Worker {
    let (host, _) = crate::tests::host("{}", dir);
    Worker {
        db: db(dir),
        shared: Arc::default(),
        host,
        stop: Arc::default(),
        revision: 0,
        deletions: 0,
        changed: false,
        purge: false,
        unkept: Vec::new(),
        unrecorded: None,
        undeleted: Vec::new(),
        deleted: HashSet::new(),
        unheard: Vec::new(),
    }
}

#[test]
fn words_not_kept_hold_their_chat_until_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let mut worker = worker(dir.path());
    let failing = |worker: &Worker| lock(&worker.shared).history.failing;
    let save = |id: &str, said: &[&str]| Job::Save(Box::new(said_by(id, NOW, said)));
    worker
        .db
        .run(
            "CREATE TRIGGER refuse BEFORE INSERT ON chats WHEN NEW.id = 'a'
             BEGIN SELECT RAISE(ABORT, 'no room'); END",
            [],
        )
        .unwrap();
    worker.work(save("a", &["Lost words", "Found"]));
    assert!(failing(&worker));
    // Nothing else that goes well says that those are safe.
    worker.work(save("b", &["Other words", "Kept"]));
    worker.work(Job::Seen("b".to_owned()));
    worker.work(Job::Launch);
    assert!(failing(&worker));
    assert_eq!(find(&worker.db, "other").len(), 1);
    worker.db.run("DROP TRIGGER refuse", []).unwrap();
    worker.keep(NOW);
    assert!(!failing(&worker));
    assert_eq!(find(&worker.db, "lost").len(), 1);
}

#[test]
fn what_was_sent_before_a_chat_went_does_not_bring_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut worker = worker(dir.path());
    say(&worker.db, "old", NOW - 100 * DAY, &["Old words", "Yes"]);
    say(&worker.db, "new", NOW, &["New words", "Yes"]);
    let keep = Keep {
        days: 90,
        favorites: true,
        filed: true,
    };
    let sent = ["old", "new"].map(|id| said_by(id, NOW - 100 * DAY, &["Old words", "Yes"]));
    assert_eq!(worker.sweep(keep, NOW).unwrap(), 1);
    let records = sent.iter().map(|words| words.record.clone()).collect();
    worker.work(Job::Records(records));
    let [old, _] = sent;
    worker.work(Job::Save(Box::new(old)));
    let left = worker
        .db
        .all("SELECT id FROM chats", [], |row| row.get::<_, String>(0))
        .unwrap();
    assert_eq!(left, ["new"]);
    // Nor does one closed before it was ever kept.
    worker.work(Job::Delete("never".to_owned(), None));
    worker.work(Job::Save(Box::new(said_by("never", NOW, &["Gone"]))));
    assert!(find(&worker.db, "gone").is_empty());
}

#[test]
fn a_chat_not_deleted_yet_is_said_so_and_goes_later() {
    let dir = tempfile::tempdir().unwrap();
    let mut worker = worker(dir.path());
    say(&worker.db, "a", NOW, &["Some words", "Yes"]);
    let refuse = "CREATE TRIGGER refuse BEFORE DELETE ON chats
                  BEGIN SELECT RAISE(ABORT, 'no room'); END";
    worker.db.run(refuse, []).unwrap();
    let (host, seen) = crate::tests::host("{}", dir.path());
    worker.host = host.clone();
    let message = json!({ "close": "a" });
    let ask = Ask::of(&host, ("shell", "shell"), "close", &message);
    worker.work(Job::Delete("a".to_owned(), Some(ask)));
    let answer = replies(&seen).pop().unwrap();
    assert_eq!(
        (&answer["ok"], &answer["action"]),
        (&json!(false), &json!("close"))
    );
    assert!(lock(&worker.shared).history.failing);
    assert_eq!(find(&worker.db, "some").len(), 1);
    worker.db.run("DROP TRIGGER refuse", []).unwrap();
    worker.keep(NOW);
    assert!(!lock(&worker.shared).history.failing);
    assert!(find(&worker.db, "some").is_empty());
}

#[test]
fn words_kept_late_undo_nothing_that_changed_since() {
    let dir = tempfile::tempdir().unwrap();
    let mut worker = worker(dir.path());
    let words = said_by("a", NOW, &["Some words", "Yes"]);
    let mut record = words.record.clone();
    record.favorite = true;
    worker.work(Job::Records(vec![record]));
    worker.work(Job::Save(Box::new(words)));
    let favorite = worker
        .db
        .one("SELECT favorite FROM chats", [], |row| {
            row.get::<_, bool>(0)
        })
        .unwrap();
    assert_eq!(favorite, Some(true));
    assert_eq!(find(&worker.db, "some").len(), 1);
}

#[test]
fn a_chat_opened_again_still_lacks_the_brief_until_it_had_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut worker = worker(dir.path());
    let mut record = said_by("a", NOW, &[]).record;
    for unbriefed in [true, false] {
        record.unbriefed = unbriefed;
        worker.work(Job::Records(vec![record.clone()]));
        lock(&worker.shared).chats.clear();
        worker.open("a", "shell", false).unwrap();
        assert_eq!(lock(&worker.shared).chats[0].unbriefed, unbriefed);
    }
}

/// The agent let go of the start of a long chat while the database refused it.
#[test]
fn words_refused_twice_are_kept_from_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut worker = worker(dir.path());
    let refuse = "CREATE TRIGGER refuse BEFORE INSERT ON chats
                  BEGIN SELECT RAISE(ABORT, 'no room'); END";
    worker.db.run(refuse, []).unwrap();
    let mut first = said_by("a", NOW, &["One", "First", "Two", "Second"]);
    first.title = Some("Numbers".to_owned());
    first.seen = false;
    worker.work(Job::Save(Box::new(first)));
    let mut second = said_by("a", NOW, &["Two", "Second", "Three"]);
    second.when = When::During;
    second.seen = false;
    worker.work(Job::Save(Box::new(second)));
    assert_eq!(worker.unkept.len(), 1);
    worker.db.run("DROP TRIGGER refuse", []).unwrap();
    worker.keep(NOW);
    let said = worker.db.messages(1).unwrap();
    let said: Vec<&str> = said.iter().map(|said| said.text.as_str()).collect();
    assert_eq!(said, ["One", "First", "Two", "Second", "Three"]);
    let kept = worker
        .db
        .one("SELECT title, unread FROM chats", [], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
        })
        .unwrap();
    assert_eq!(kept, Some(("Numbers".to_owned(), true)));
}

/// The database has the chat as it was long ago, and refused what is new.
#[test]
fn a_chat_with_words_still_to_be_kept_is_not_old() {
    let dir = tempfile::tempdir().unwrap();
    let mut worker = worker(dir.path());
    for id in ["words", "record", "old"] {
        say(&worker.db, id, NOW - 100 * DAY, &["Long ago", "Yes"]);
    }
    let refuse = "CREATE TRIGGER refuse BEFORE UPDATE ON chats
                  BEGIN SELECT RAISE(ABORT, 'no room'); END";
    worker.db.run(refuse, []).unwrap();
    let words = said_by("words", NOW, &["Long ago", "Yes", "Today"]);
    worker.work(Job::Save(Box::new(words)));
    let mut record = said_by("record", NOW - 100 * DAY, &[]).record;
    record.favorite = true;
    worker.work(Job::Records(vec![record]));
    let keep = Keep {
        days: 90,
        favorites: true,
        filed: true,
    };
    let (host, _) = crate::tests::host("{}", dir.path());
    let message = json!({ "keep_chats": { "days": 90, "favorites": true, "filed": true } });
    let ask = Ask::of(&host, ("shell", "shell"), "keep_chats", &message);
    let told = worker.answer(&ask, NOW).unwrap().unwrap();
    assert_eq!(told["would_delete"], 1);
    assert_eq!(worker.sweep(keep, NOW).unwrap(), 1);
    worker.db.run("DROP TRIGGER refuse", []).unwrap();
    worker.keep(NOW);
    assert_eq!(find(&worker.db, "today").len(), 1);
    assert_eq!(worker.sweep(keep, NOW).unwrap(), 0);
    let left = worker
        .db
        .all("SELECT id FROM chats ORDER BY id", [], |row| {
            row.get::<_, String>(0)
        })
        .unwrap();
    assert_eq!(left, ["record", "words"]);
}

#[test]
fn a_search_is_read_a_page_at_a_time_to_its_end() {
    let dir = tempfile::tempdir().unwrap();
    let db = db(dir.path());
    for n in 0..5 {
        say(&db, &format!("c{n}"), NOW - n, &["Plan a trip", "To Bern."]);
    }
    let now = Now {
        time: NOW,
        working: &HashSet::new(),
    };
    let (mut after, mut found): (Option<String>, Vec<String>) = (None, Vec::new());
    loop {
        let page = db
            .search("bern", (Place::All, None), after.as_deref(), 2, &now)
            .unwrap();
        let hits = page["hits"].as_array().unwrap();
        assert!(hits.len() <= 2);
        found.extend(hits.iter().map(|hit| hit["chat"].as_str().unwrap().into()));
        after = page["next"].as_str().map(str::to_owned);
        assert_eq!(page["more"], after.is_some());
        if after.is_none() {
            break;
        }
    }
    assert_eq!(found, ["c0", "c1", "c2", "c3", "c4"]);
}

/// A plugin that was off while its chats were deleted hears of each as it asks
/// for them again.
#[test]
fn keeping_a_chat_that_is_gone_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let (one, two, stays) = (app.start(), app.start(), app.start());
    for id in [&one, &two, &stays] {
        app.hear(id, vec![user("Hi"), agent("Hello")], Status::Idle);
    }
    let keep = |id: &str| json!({ "keep_chat": id, "on": true, "by": "crew" });
    for id in [&one, &two] {
        assert_eq!(app.ask(json!({ "close": id }))["ok"], true);
    }
    for id in [one.as_str(), two.as_str(), "never"] {
        let answer = app.ask(keep(id));
        assert_eq!(
            (&answer["ok"], &answer["gone"]),
            (&json!(true), &json!(true))
        );
        assert!(!lock(&app.chats.state).kept.has(id));
    }
    assert_ne!(app.ask(keep(&stays))["gone"], true);
    // Nor is one gone that only left memory.
    app.ask(json!({ "history": "recent" }));
    lock(&app.chats.state).chats.retain(|chat| chat.id != stays);
    assert_eq!(app.ask(keep(&stays))["gone"], false);
    assert!(lock(&app.chats.state).kept.has(&stays));
}

/// A database that can't be read says nothing of which chats are deleted.
#[test]
fn no_chat_is_gone_because_the_history_did_not_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let store = app.chats.store.clone().unwrap().with_extension("sqlite");
    drop(app);
    for file in std::fs::read_dir(store.parent().unwrap()).unwrap() {
        let file = file.unwrap().path();
        if file.to_string_lossy().contains(".sqlite") {
            std::fs::remove_file(file).unwrap();
        }
    }
    std::fs::create_dir(&store).unwrap();
    app = App::open(dir.path(), SETTINGS);
    assert!(!lock(&app.chats.state).history.on());
    let answer = app.ask(json!({ "keep_chat": "a", "on": true, "by": "crew" }));
    assert_eq!(
        (&answer["ok"], &answer["gone"]),
        (&json!(true), &Value::Null)
    );
    assert!(lock(&app.chats.state).kept.has("a"));
}

/// Whoever may drive chats closes only its own, loaded or not: another's stays
/// kept.
#[test]
fn a_refused_close_leaves_a_chat_kept() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let settings = SETTINGS.replace(r#"["shell"]"#, r#"["shell", "other"]"#);
    let mut app = App::open(dir.path(), &settings);
    let id = app.start();
    app.hear(&id, vec![user("Hi"), agent("Hello")], Status::Idle);
    app.ask(json!({ "keep_chat": id, "on": true, "by": "crew" }));
    for loaded in [true, false] {
        if !loaded {
            app.ask(json!({ "history": "recent" }));
            lock(&app.chats.state).chats.clear();
        }
        let reply = format!("other-{loaded}");
        let close = json!({ "close": id, "id": reply }).to_string();
        app.chats.receive(&app.host, "other", message(&close));
        let answer = app.until("the refusal", |app| {
            (replies(&app.seen).into_iter()).find(|answer| answer["reply"] == reply)
        });
        assert_eq!(answer["error"], "no such chat", "{loaded}");
        assert!(lock(&app.chats.state).kept.has(&id), "{loaded}");
    }
    assert_eq!(app.ask(json!({ "close": id }))["ok"], true);
    assert!(!lock(&app.chats.state).kept.has(&id));
}

#[test]
fn saved_pokes_keep_their_sender_without_polluting_search() {
    use {
        crate::history::said,
        herdr_chat_protocol::{Entry, EntryId, EntryKind, Guest, Transcript},
        moonframe_chat_view::{Limits, Row, poke, prepare},
    };

    let dir = tempfile::tempdir().unwrap();
    let db = db(dir.path());
    let transcript = Transcript {
        entries: vec![
            Entry {
                id: EntryId(1),
                kind: EntryKind::User {
                    text: poke::poke("forum", "Done with cart.ts?"),
                    files: 0,
                    note: None,
                    guest: None,
                },
            },
            Entry {
                id: EntryId(2),
                kind: EntryKind::Agent {
                    text: "Yes, all tests pass.".to_owned(),
                },
            },
        ],
        ..Transcript::default()
    };

    let mut words = said_by("poked", NOW, &[]);
    words.said = said::of(&transcript);
    assert_eq!(words.said[0].poke.as_deref(), Some("forum"));
    assert_eq!(words.said[0].text, "Done with cart.ts?");

    db.save(&words, NOW).unwrap();
    // Title and search see only the visible body, never the `<app-poke>` wrapper rules.
    assert!(find(&db, "cart").iter().any(|(id, _)| id == "poked"));
    assert!(find(&db, "app-poke").is_empty());

    // Restoring from SQLite keeps the poke sender in the rendered view.
    let loaded = db.said("poked").unwrap();
    assert_eq!(loaded, words.said);
    let restored = Transcript {
        entries: said::entries(loaded),
        ..Transcript::default()
    };
    let view = prepare(&restored, &Limits::FULL);
    match &view.rows[0] {
        Row::User { text, poke, .. } => {
            assert_eq!(text, "Done with cart.ts?");
            assert_eq!(poke.as_deref(), Some("forum"));
        },
        other => panic!("expected poked user row, got {other:?}"),
    }

    // A guest message containing `<app-poke>` is never saved or restored as a poke.
    let spoofed_poke = poke::poke("forum", "Not a poke");
    let guest_transcript = Transcript {
        entries: vec![Entry {
            id: EntryId(1),
            kind: EntryKind::User {
                text: spoofed_poke.clone(),
                files: 0,
                note: None,
                guest: Some(Guest {
                    name: "Bob".to_owned(),
                    tool: "tma".to_owned(),
                }),
            },
        }],
        ..Transcript::default()
    };
    let mut guest_words = said_by("guest", NOW, &[]);
    guest_words.said = said::of(&guest_transcript);
    assert_eq!(guest_words.said[0].poke, None);
    assert_eq!(guest_words.said[0].text, spoofed_poke);
    db.save(&guest_words, NOW).unwrap();
    let guest_restored = Transcript {
        entries: said::entries(db.said("guest").unwrap()),
        ..Transcript::default()
    };
    match &prepare(&guest_restored, &Limits::FULL).rows[0] {
        Row::User {
            text, guest, poke, ..
        } => {
            assert_eq!(text, &spoofed_poke);
            assert_eq!(guest.as_deref(), Some("Bob via tma"));
            assert_eq!(*poke, None);
        },
        other => panic!("expected guest user row, got {other:?}"),
    }

    // Claude's JSONL reader also preserves the poke sender.
    let path = dir.path().join("poked.jsonl");
    let line = json!({
        "type": "user",
        "message": { "content": poke::poke("forum", "Ready for 2.4?") }
    });
    std::fs::write(&path, format!("{line}\n")).unwrap();
    let (from_claude, _) = claude::read(&path, || false).unwrap();
    assert_eq!(from_claude.len(), 1);
    assert_eq!(from_claude[0].poke.as_deref(), Some("forum"));
    assert_eq!(from_claude[0].text, "Ready for 2.4?");
}
