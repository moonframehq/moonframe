//! The history as a mod has it, through the provider's own messages.

// keep-sorted start
mod branch;
mod kept;
mod named;
mod said;
mod visibility;
// keep-sorted end

use {
    super::*,
    crate::{
        Chat, Phase, room,
        tests::{Seen, chats, message, published, replies},
        wake,
    },
    herdr_chat_protocol::{Entry, EntryId, Status, TurnEnd, TurnSummary},
};

const SETTINGS: &str = r#"{ "history": true, "keep": 3, "starters": ["shell"], "store": "STORE", "program": "/nowhere/herdr-acp" }"#;

fn user(text: &str) -> EntryKind {
    EntryKind::User {
        text: text.to_owned(),
        files: 0,
        note: None,
        guest: None,
    }
}

fn agent(text: &str) -> EntryKind {
    EntryKind::Agent {
        text: text.to_owned(),
    }
}

/// An app with a history, as a mod drives it.
struct App {
    chats: Chats,
    host: Handle,
    seen: Seen,
}

impl App {
    fn open(dir: &Path, settings: &str) -> Self {
        let (chats, host, seen) = chats(dir, settings);
        Self { chats, host, seen }
    }

    fn send(&mut self, sent: &Value) {
        use moonframe_providers::Native as _;
        self.chats
            .receive(&self.host, "shell", message(&sent.to_string()));
    }

    /// Ticks until `ready` finds something.
    fn until<T>(&mut self, what: &str, ready: impl Fn(&Self) -> Option<T>) -> T {
        use moonframe_providers::Native as _;
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.chats.tick(&self.host);
            if let Some(found) = ready(self) {
                return found;
            }
            assert!(Instant::now() < deadline, "{what} never came");
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// The answer to `sent`.
    fn ask(&mut self, mut sent: Value) -> Value {
        use moonframe_providers::Native as _;
        let id = format!("ask-{}", self.seen.lock().unwrap().len());
        sent["id"] = json!(id);
        self.send(&sent);
        let answer = self.until(&sent.to_string(), |app| {
            replies(&app.seen)
                .into_iter()
                .find(|answer| answer["reply"] == id)
        });
        // What it changed is shared by now.
        self.chats.tick(&self.host);
        answer
    }

    fn start(&mut self) -> String {
        let answer = self.ask(json!({ "start": "claude" }));
        answer["chat"].as_str().unwrap().to_owned()
    }

    /// The chat `id` hears `kind` from its program, and then how it stands.
    fn hear(&self, id: &str, kinds: Vec<EntryKind>, status: Status) {
        let mut state = lock(&self.chats.state);
        for kind in kinds {
            let told = match kind {
                EntryKind::User { .. } => Told::Prompt,
                EntryKind::Turn(_) => Told::TurnEnded,
                _ => Told::Other,
            };
            let chat = state.chat_mut(id).unwrap();
            chat.phase = Phase::Live;
            let transcript = chat
                .transcript
                .get_or_insert_with(|| Transcript::new("Claude"));
            transcript.status = Status::Working;
            let next = transcript.entries.len() as u64 + 1;
            transcript.entries.push(Entry {
                id: EntryId(next),
                kind,
            });
            heard(&mut state, id, told);
        }
        let chat = state.chat_mut(id).unwrap();
        chat.transcript.as_mut().unwrap().status = status;
        heard(&mut state, id, Told::Other);
    }

    /// A turn, heard live, whole.
    fn turn(&self, id: &str, ask: &str, answer: &str) {
        self.hear(id, vec![user(ask), agent(answer)], Status::Idle);
    }

    fn end(&self, id: &str) {
        let mut state = lock(&self.chats.state);
        state.chat_mut(id).unwrap().phase = Phase::Ended("stopped".to_owned());
        state.unsaved = true;
    }

    fn rows(&mut self, place: &str) -> Vec<Value> {
        let answer = self.ask(json!({ "history": place }));
        assert_eq!(answer["ok"], true, "{answer}");
        answer["rows"].as_array().unwrap().clone()
    }

    fn row(&mut self, id: &str) -> Value {
        let rows = self.rows("recent");
        let found = rows.into_iter().find(|row| row["chat"] == id);
        found.unwrap_or_default()
    }

    fn loaded(&self) -> Vec<Value> {
        published(&self.seen)["chats"].as_array().unwrap().clone()
    }

    fn history(&self) -> Value {
        published(&self.seen)["history"].clone()
    }
}

/// Chats one after another, each with a turn of its own, all ended.
fn filled(dir: &Path, count: usize) -> (App, Vec<String>) {
    let mut app = App::open(dir, SETTINGS);
    let ids = (0..count)
        .map(|n| {
            let id = app.start();
            app.turn(&id, &format!("Ask number{n}"), &format!("Answer {n}"));
            app.end(&id);
            // Told apart by the time.
            thread::sleep(Duration::from_millis(3));
            id
        })
        .collect();
    (app, ids)
}

/// The chats that left memory have ids too, which a clock set back would give
/// again.
#[test]
fn a_new_chat_never_takes_the_id_of_one_that_is_not_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let (app, ids) = filled(dir.path(), 6);
    drop(app);
    let mut app = App::open(dir.path(), SETTINGS);
    assert!(app.loaded().iter().all(|chat| chat["id"] != ids[0]));
    // The first count of this launch, at the time of the first chat.
    let (then, count) = ids[0].split_once('-').unwrap();
    assert_eq!(count, "1");
    let id = app.chats.new_id(then.parse().unwrap());
    assert!(!ids.contains(&id), "{id} in {ids:?}");
}

#[test]
fn an_app_that_asks_for_no_history_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let settings = SETTINGS.replace(r#""history": true, "#, "");
    let mut app = App::open(dir.path(), &settings);
    assert_eq!(app.history(), Value::Null);
    let answer = app.ask(json!({ "history": "recent" }));
    assert_eq!(answer["ok"], false);
    assert!(!dir.path().join("chats.sqlite").exists());
}

#[test]
fn only_starters_read_it() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _) = filled(dir.path(), 1);
    app.chats.receive(
        &app.host,
        "other",
        message(r#"{ "search": "ask", "id": "x" }"#),
    );
    let answers = replies(&app.seen);
    let answer = answers.iter().find(|answer| answer["reply"] == "x");
    assert_eq!(answer.unwrap()["ok"], false);
}

#[test]
fn a_component_the_settings_name_may_read_the_history_and_no_more() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let settings = SETTINGS.replacen(
        '{',
        r#"{ "list_only": ["window-*"], "components": ["window-*/chats-window"], "#,
        1,
    );
    let mut app = App::open(dir.path(), &settings);
    let id = app.start();
    app.turn(&id, "my question", "a secret answer");
    let mut ask = |from: &str, sent: Value| {
        app.chats
            .receive(&app.host, from, message(&sent.to_string()));
        app.until("an answer", |app| {
            let answers = replies(&app.seen).into_iter();
            answers.rev().find(|answer| answer["reply"] == sent["id"])
        })
    };
    let view = "window-1#shown/chats-window#c";
    let week = json!({ "history": "recent", "days": 7, "id": "w" });
    let page = ask(view, week);
    let row = &page["rows"][0];
    assert_eq!(row["chat"], json!(id), "{page}");
    assert_eq!(
        (&row["agent"], &row["messages"]),
        (&json!("claude"), &json!(2))
    );
    assert_eq!(page["today"].as_str().unwrap().len(), 10);
    // Long ago there was none.
    let none = json!({ "history": "recent", "from": "2001-01-01", "to": "2001-01-02", "id": "o" });
    assert_eq!(ask(view, none)["rows"], json!([]));
    let read = ask(
        view,
        json!({ "read_chat": id, "words": "secret", "id": "r" }),
    );
    assert_eq!(
        (&read["count"], &read["messages"][1]["marks"]),
        (&json!(2), &json!([[3, 8]])),
        "{read}"
    );
    assert_eq!(
        ask(view, json!({ "read_chat": "no", "id": "n" }))["ok"],
        false
    );
    let hits = ask(view, json!({ "search": "secret", "id": "h" }));
    assert_eq!(hits["hits"].as_array().unwrap().len(), 1);
    // A search keeps to the days asked too.
    for (days, found) in [
        (json!({ "days": 1 }), 1),
        (json!({ "to": "2001-01-02" }), 0),
    ] {
        let mut sent = json!({ "search": "secret", "id": days.to_string() });
        sent.as_object_mut()
            .unwrap()
            .extend(days.as_object().unwrap().clone());
        let hits = ask(view, sent);
        assert_eq!(hits["hits"].as_array().unwrap().len(), found, "{days}");
    }
    // It is all it may ask, and the window that draws it may ask nothing.
    for (from, sent) in [
        ("window-1", json!({ "history": "recent", "id": "a" })),
        ("window-1", json!({ "read_chat": id, "id": "b" })),
        ("window-1/other#c", json!({ "search": "secret", "id": "c" })),
        (view, json!({ "open_past": id, "id": "d" })),
        (view, json!({ "history": "recent", "focus": id, "id": "e" })),
        (view, json!({ "prompt": "Hi", "chat": id, "id": "f" })),
        (view, json!({ "history": "recent", "close": id, "id": "g" })),
    ] {
        assert_eq!(ask(from, sent.clone())["ok"], false, "{sent}");
    }
}

#[test]
fn a_chat_that_leaves_memory_is_still_there_to_read_and_search() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = filled(dir.path(), 8);
    let loaded = app.loaded();
    assert!(loaded.len() < 8, "{} loaded", loaded.len());
    assert!(loaded.iter().all(|chat| chat["id"] != ids[0]));
    let rows = app.rows("recent");
    let newest: Vec<&str> = rows
        .iter()
        .map(|row| row["chat"].as_str().unwrap())
        .collect();
    let mut expected: Vec<&str> = ids.iter().map(String::as_str).collect();
    expected.reverse();
    assert_eq!(newest, expected);
    assert_eq!(rows[7]["title"], "Ask number0");
    assert_eq!(rows[7]["reply"], "Answer 0");
    assert_eq!(rows[7]["day"], "Today");

    // In pages, each chat once.
    let mut paged = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = app.ask(json!({ "history": "recent", "limit": 3, "after": after }));
        paged.extend(
            page["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["chat"].clone()),
        );
        after = page["next"].clone();
        if after.is_null() {
            break;
        }
    }
    assert_eq!(paged, expected);

    let found = app.ask(json!({ "search": "NUMBER0", "seq": 7 }));
    assert_eq!((&found["seq"], &found["more"]), (&json!(7), &json!(false)));
    let hits = found["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["chat"], ids[0]);
    assert_eq!(
        (&hits[0]["before"], &hits[0]["found"]),
        (&json!("Ask "), &json!("number0"))
    );

    // Opened, it has its words with no agent at all.
    let opened = app.ask(json!({ "open_past": ids[0] }));
    assert_eq!(opened["chat"], ids[0]);
    let first = app.loaded()[0].clone();
    assert_eq!(
        (&first["id"], &first["status"]),
        (&json!(ids[0]), &json!("ended"))
    );
    let view = first["view"].to_string();
    assert!(
        view.contains("Ask number0") && view.contains("Answer 0"),
        "{view}"
    );
    // Its session was never known, so it can't go on; it stays readable.
    let resumed = app.ask(json!({ "resume": ids[0] }));
    assert_eq!(resumed["ok"], false);
    assert!(resumed["error"].as_str().unwrap().contains("can't go on"));
    let first = app.loaded()[0].clone();
    assert_eq!(first["status"], "failed");
    assert!(first["view"].to_string().contains("Answer 0"));
    assert_eq!(app.ask(json!({ "open_past": "none" }))["ok"], false);
}

#[test]
fn it_is_all_there_at_the_next_launch() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = filled(dir.path(), 6);
    // The app closes in the middle of this one's turn.
    let running = app.start();
    app.hear(
        &running,
        vec![user("Half"), agent("way there")],
        Status::Working,
    );
    drop(app);
    let mut app = App::open(dir.path(), SETTINGS);
    assert_eq!(app.history()["total"], 7);
    assert_eq!(app.rows("recent").len(), 7);
    assert_eq!(app.row(&running)["reply"], "way there");
    assert_eq!(app.row(&running)["unread"], false);
    // One that is loaded, but whose agent told nothing yet, shows its words.
    let id = ids[5].clone();
    app.send(&json!({ "focus": id }));
    app.until("the words", |app| {
        let chats = app.loaded();
        let chat = chats.iter().find(|chat| chat["id"] == id)?.clone();
        chat["view"].to_string().contains("Answer 5").then_some(())
    });
}

#[test]
fn chats_from_before_it_are_taken_in_and_are_not_new() {
    let dir = tempfile::tempdir().unwrap();
    let without = SETTINGS.replace(r#""history": true, "#, "");
    let mut app = App::open(dir.path(), &without);
    let ids: Vec<String> = (0..3).map(|_| app.start()).collect();
    app.ask(json!({ "favorite": ids[0], "on": true }));
    drop(app);
    let mut app = App::open(dir.path(), SETTINGS);
    assert_eq!(app.rows("recent").len(), 3);
    assert_eq!(app.rows("favorites")[0]["chat"], ids[0]);
    // Its program tells what was said before: old news.
    let before = app.row(&ids[1])["updated"].clone();
    {
        let mut state = lock(&app.chats.state);
        let chat = state.chat_mut(&ids[1]).unwrap();
        chat.phase = Phase::Live;
        let mut transcript = Transcript::new("Claude");
        transcript.status = Status::Idle;
        for (id, kind) in [user("Before"), agent("Then")].into_iter().enumerate() {
            let id = EntryId(id as u64 + 1);
            transcript.entries.push(Entry { id, kind });
        }
        chat.transcript = Some(transcript);
        heard(&mut state, &ids[1], Told::All);
    }
    let row = app.row(&ids[1]);
    assert_eq!(
        (&row["title"], &row["unread"]),
        (&json!("Before"), &json!(false))
    );
    assert_eq!(row["updated"], before);
    app.turn(&ids[1], "More", "Now");
    assert_eq!(app.row(&ids[1])["unread"], true);
}

#[test]
fn a_chat_is_unread_until_a_window_shows_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let (seen, other) = (app.start(), app.start());
    app.ask(json!({ "viewing": seen }));
    app.hear(&other, vec![user("Hi")], Status::Working);
    let row = app.row(&other);
    assert_eq!(
        (&row["working"], &row["unread"]),
        (&json!(true), &json!(false))
    );
    let revision = app.history()["revision"].as_u64().unwrap();
    app.hear(&other, vec![agent("Done")], Status::Idle);
    app.turn(&seen, "Hi", "Done");
    let row = app.row(&other);
    assert_eq!(
        (&row["working"], &row["unread"]),
        (&json!(false), &json!(true))
    );
    assert_eq!(app.row(&seen)["unread"], false);
    assert_eq!(app.history()["unread"], 1);
    assert!(app.history()["revision"].as_u64().unwrap() > revision);
    // The list of chats says so too, for a sidebar that may not read them.
    let listed = |app: &App, id: &str| lock(&app.chats.state).history.unread(id);
    assert!(listed(&app, &other) && !listed(&app, &seen));
    // Shown, it is read; unread again if the user says so; and so on.
    app.ask(json!({ "viewing": other }));
    assert_eq!(app.row(&other)["unread"], false);
    assert!(!listed(&app, &other));
    app.ask(json!({ "read": other, "on": false }));
    assert_eq!(app.row(&other)["unread"], true);
    assert!(listed(&app, &other));
    app.ask(json!({ "viewing": false }));
    app.turn(&seen, "Again", "Done");
    app.rows("recent");
    assert_eq!(app.history()["unread"], 2);
    app.ask(json!({ "read": seen }));
    assert_eq!(app.history()["unread"], 1);
    assert_eq!(app.ask(json!({ "read": true }))["ok"], true);
    assert_eq!(app.history()["unread"], 0);
    assert!(!listed(&app, &other) && !listed(&app, &seen));
}

#[test]
fn chats_that_show_beside_the_one_viewed_are_read_too() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let (seen, next, other) = (app.start(), app.start(), app.start());
    app.ask(json!({ "viewing": seen, "beside": [next, 7] }));
    for id in [&seen, &next, &other] {
        app.turn(id, "Hi", "Done");
    }
    let unread = |app: &mut App| [&seen, &next, &other].map(|id| app.row(id)["unread"] == true);
    assert_eq!(unread(&mut app), [false, false, true]);
    app.ask(json!({ "viewing": seen }));
    app.turn(&next, "More", "Done");
    assert_eq!(unread(&mut app), [false, true, true]);
}

#[test]
fn chats_open_behind_another_window_are_not_read_and_stay_shared_whole() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let ids: Vec<String> = (0..6).map(|_| app.start()).collect();
    app.ask(json!({ "viewing": false, "open": ids[..5] }));
    app.send(&json!({ "focus": ids[0] }));
    for id in &ids[1..5] {
        app.send(&json!({ "focus": id, "beside": true }));
    }
    app.turn(&ids[1], "Hi", "Done");
    assert_eq!(app.row(&ids[1])["unread"], true);
    {
        let state = lock(&app.chats.state);
        assert_eq!(state.shown.rank(&ids[0]), Some(0), "the current one");
        for id in &ids[..5] {
            assert!(state.is_busy(id) && state.shown.rank(id).is_some());
        }
        assert!(!state.history.is_open(&ids[5]));
    }
    // As tabs they are kept, and make room for others that are drawn.
    app.ask(json!({ "viewing": ids[0], "open": ids[0], "tabs": ids[1..5] }));
    app.send(&json!({ "focus": ids[5] }));
    {
        let state = lock(&app.chats.state);
        assert_eq!(state.shown.ids().len(), 4);
        assert!(ids[..5].iter().all(|id| state.history.is_open(id)));
        assert!(!state.history.sees(&ids[1]));
    }
    app.ask(json!({ "viewing": ids[0], "open": ids[0] }));
    assert!(!lock(&app.chats.state).history.is_open(&ids[1]));
}

/// Such as the one that thinks of what to ask next, in `user:ideas`.
#[test]
fn a_chat_the_app_runs_for_itself_is_not_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().canonicalize().unwrap();
    let places = ["mods", "ideas"].map(|name| {
        let folder = user.join(name);
        std::fs::create_dir(&folder).unwrap();
        folder
    });
    assert_eq!(place::over("user:mods", &places[0]), Some(user.clone()));
    assert_eq!(place::over("/elsewhere", &places[0]), None);
    let mut app = App::open(dir.path(), SETTINGS);
    lock(&app.chats.state).history.places = Some((user, places[0].clone()));
    let start = |app: &mut App, folder: &Path| {
        let started = app.ask(json!({ "start": "claude", "cwd": folder }));
        started["chat"].as_str().unwrap().to_owned()
    };
    let own = start(&mut app, &places[0]);
    let errand = start(&mut app, &places[1]);
    // Wherever else the user has one work.
    let away = tempfile::tempdir().unwrap();
    let away = start(&mut app, away.path());
    for id in [&own, &errand, &away] {
        app.turn(id, "Think", "Thought");
    }
    let rows = app.rows("recent");
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["chat"] != errand));
    assert_eq!(
        (&app.history()["total"], &app.history()["unread"]),
        (&json!(2), &json!(2))
    );
    let found = app.ask(json!({ "search": "thought" }));
    assert_eq!(found["hits"].as_array().unwrap().len(), 2);
    assert_eq!(app.loaded().len(), 3, "it runs like any other");
    assert_eq!(app.ask(json!({ "close": errand }))["ok"], true);
    app.rows("recent");
    assert!(lock(&app.chats.state).history.holds(), "nothing failed");
}

/// The app says that a window closed, which no mod in it can.
#[test]
fn a_closed_window_shows_no_chat() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let (closed, open) = (app.start(), app.start());
    let window = |id: u64| Origin::from(Some(id));
    {
        let mut state = lock(&app.chats.state);
        let history = &mut state.history;
        history.view((window(1), "shell".to_owned()), Some(&closed));
        history.view((window(1), "shell/list#a".to_owned()), Some(&closed));
        history.view((window(2), "shell".to_owned()), Some(&open));
    }
    app.turn(&closed, "Hi", "Hello");
    app.turn(&open, "Hi", "Hello");
    app.rows("recent");
    assert_eq!(app.history()["unread"], 0);
    let gone = json!({ "closed": true });
    // A mod that says so closes nothing.
    assert!(!app.chats.heard_hold((window(1), "shell".to_owned()), &gone));
    assert!(lock(&app.chats.state).history.sees(&closed));
    assert!(app.chats.heard_hold((window(1), String::new()), &gone));
    app.turn(&closed, "More", "Done");
    app.turn(&open, "More", "Done");
    assert_eq!(app.row(&closed)["unread"], true);
    assert_eq!(app.row(&open)["unread"], false);
}

#[test]
fn a_folder_made_for_a_chat_has_it_or_is_not_made() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = filled(dir.path(), 2);
    for chat in [json!("gone"), json!(false)] {
        let refused = app.ask(json!({ "new_folder": "Trips", "chat": chat }));
        assert_eq!(refused["ok"], false, "{refused}");
    }
    // Nothing is left of those refused: the name is free.
    let made = app.ask(json!({ "new_folder": "Trips", "chat": ids[0] }));
    assert_eq!(made["ok"], true, "{made}");
    let folder = |app: &mut App, id: &Value| app.ask(json!({ "about_chat": id }))["folder"].clone();
    assert_eq!(folder(&mut app, &json!(ids[0])), made["folder"]);
    assert_ne!(folder(&mut app, &json!(ids[1])), made["folder"]);
}

#[test]
fn folders_hold_chats_and_let_them_go() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = filled(dir.path(), 5);
    let made = app.ask(json!({ "new_folder": "  Trips " }));
    let trips = made["folder"].as_str().unwrap().to_owned();
    app.ask(json!({ "new_folder": "Éclairs" }));
    for bad in ["", " ", "trips"] {
        assert_eq!(
            app.ask(json!({ "new_folder": bad }))["ok"],
            false,
            "{bad:?}"
        );
    }
    // One that is loaded, and one that is not.
    for id in [&ids[0], &ids[4]] {
        assert_eq!(app.ask(json!({ "move": id, "folder": trips }))["ok"], true);
    }
    assert_eq!(
        app.ask(json!({ "move": ids[1], "folder": "folder-99" }))["ok"],
        false
    );
    assert_eq!(
        app.ask(json!({ "move": "none", "folder": trips }))["ok"],
        false
    );
    let folders = app.history()["folders"].clone();
    assert_eq!(folders[0]["name"], "Éclairs");
    assert_eq!(
        (
            &folders[1]["name"],
            &folders[1]["count"],
            &folders[1]["unread"]
        ),
        (&json!("Trips"), &json!(2), &json!(2))
    );
    assert_eq!(app.rows(&trips).len(), 2);
    assert_eq!(app.row(&ids[0])["folder"], trips);
    let found = app.ask(json!({ "search": "answer", "folder": trips }));
    assert_eq!(found["hits"].as_array().unwrap().len(), 2);
    app.ask(json!({ "move": ids[4], "folder": false }));
    assert_eq!(app.rows(&trips).len(), 1);
    app.ask(json!({ "rename_folder": trips, "name": "Travel" }));
    assert_eq!(app.history()["folders"][1]["name"], "Travel");
    app.ask(json!({ "delete_folder": trips }));
    assert_eq!(app.history()["folders"].as_array().unwrap().len(), 1);
    assert_eq!(app.rows("recent").len(), 5);
    assert_eq!(app.row(&ids[0])["folder"], Value::Null);
}

#[test]
fn any_chat_can_be_a_favorite_or_deleted_with_its_words() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = filled(dir.path(), 8);
    for id in [&ids[0], &ids[7]] {
        assert_eq!(app.ask(json!({ "favorite": id, "on": true }))["ok"], true);
    }
    assert_eq!(app.rows("favorites").len(), 2);
    assert_eq!(app.ask(json!({ "history": "recent" }))["deletions"], 0);
    for id in [&ids[0], &ids[7]] {
        assert_eq!(app.ask(json!({ "close": id }))["ok"], true);
    }
    assert_eq!(app.rows("favorites").len(), 0);
    assert_eq!(app.history()["total"], 6);
    let found = app.ask(json!({ "search": "number0" }));
    assert_eq!(found["deletions"], 2);
    assert_eq!(found["hits"].as_array().unwrap().len(), 0);
    drop(app);
    let mut app = App::open(dir.path(), SETTINGS);
    assert_eq!(app.rows("recent").len(), 6);
}

#[test]
fn old_chats_go_only_once_the_user_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = filled(dir.path(), 6);
    let folder = app.ask(json!({ "new_folder": "Kept" }))["folder"].clone();
    app.ask(json!({ "move": ids[0], "folder": folder }));
    app.ask(json!({ "favorite": ids[1], "on": true }));
    drop(app);
    // A hundred days pass.
    let long = 100 * 24 * 60 * 60 * 1000_i64;
    let db = rusqlite::Connection::open(dir.path().join("chats.sqlite")).unwrap();
    db.execute(
        "UPDATE chats SET updated = updated - ?1, aged = aged - ?1",
        [long],
    )
    .unwrap();
    drop(db);
    let mut app = App::open(dir.path(), SETTINGS);
    let pick = |days: u32, filed: bool| json!({ "days": days, "favorites": true, "filed": filed });
    assert_eq!(
        app.ask(json!({ "keep_chats": pick(31, true) }))["ok"],
        false
    );
    assert_eq!(
        app.ask(json!({ "keep_chats": { "days": 30 }, "confirm": true }))["ok"],
        false
    );
    let asked = app.ask(json!({ "keep_chats": pick(365, true) }));
    assert_eq!(asked["would_delete"], 0);
    let asked = app.ask(json!({ "keep_chats": pick(90, false) }));
    assert_eq!(asked["would_delete"], 5);
    // One a plugin keeps stays, whatever is picked, until it lets go or is
    // gone itself.
    let hold = |on: bool| json!({ "keep_chat": ids[2], "on": on, "by": "crew" });
    let mut would = |ask: Value| {
        app.ask(ask);
        app.ask(json!({ "keep_chats": pick(90, false) }))["would_delete"].clone()
    };
    assert_eq!(would(hold(true)), 4);
    assert_eq!(would(json!({ "keep_only": ["crew", "notes"] })), 4);
    assert_eq!(would(json!({ "keep_only": {} })), 5);
    assert_eq!(would(hold(true)), 4);
    assert_eq!(would(hold(false)), 5);
    // One runs, and one is open in a window: neither goes.
    {
        let mut state = lock(&app.chats.state);
        state.chat_mut(&ids[5]).unwrap().phase = Phase::Live;
    }
    app.ask(json!({ "viewing": ids[4] }));
    // One a window showed before, and shows no more, is as old as it is.
    app.ask(json!({ "open_past": ids[3] }));
    let asked = app.ask(json!({ "keep_chats": pick(90, true) }));
    assert_eq!(asked["would_delete"], 2);
    assert_eq!(
        (&app.history()["total"], &app.history()["keep"]["days"]),
        (&json!(6), &json!(0))
    );
    // Behind another window it is still open.
    app.ask(json!({ "viewing": false, "open": ids[4] }));
    let done = app.ask(json!({ "keep_chats": pick(90, true), "confirm": true }));
    assert_eq!(done["deleted"], 2);
    let removed = replies(&app.seen)
        .into_iter()
        .filter_map(|msg| msg.get("deleted_chats").cloned())
        .flat_map(|batch| serde_json::from_value::<Vec<String>>(batch).unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(removed, [ids[2].clone(), ids[3].clone()].into());
    let missing = app.ask(json!({ "open_past": ids[2], "wake": false }));
    assert_eq!(missing["ok"], false);
    assert_eq!(missing["gone"], true);
    let left = app.rows("recent");
    let left: Vec<&str> = left
        .iter()
        .map(|row| row["chat"].as_str().unwrap())
        .collect();
    assert_eq!(
        left,
        [&ids[5], &ids[4], &ids[1], &ids[0]].map(String::as_str)
    );
    assert_eq!(app.history()["keep"], pick(90, true));
}

#[test]
fn chats_work_when_the_database_cannot_be_opened() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("chats.sqlite"),
        "no database, for sure ".repeat(100),
    )
    .unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let id = app.start();
    assert_eq!(app.loaded()[0]["id"], id);
    assert!(app.history()["error"].is_string());
    assert_eq!(app.ask(json!({ "history": "recent" }))["ok"], false);
    // As without a history, favorites stay loaded.
    app.ask(json!({ "favorite": id, "on": true }));
    for _ in 0..5 {
        app.start();
    }
    assert_eq!(app.loaded().len(), 4);
    let left = std::fs::read(dir.path().join("chats.sqlite")).unwrap();
    assert!(left.starts_with(b"no database"), "it is left as it was");
}

/// An agent that starts and can't load its session tells nothing but why.
#[test]
fn a_failed_resume_keeps_the_words_and_says_why() {
    let mut chat = room::tests::busy(0, 1, Phase::Ended("stopped".to_owned()));
    chat.session = Some("no-such-session".to_owned());
    chat.hold_words();
    chat.transcript = Some(Transcript::new("Claude"));
    chat.draw();
    assert!(
        chat.told()
            .is_some_and(|told| told.entries.iter().any(super::said::is))
    );
    let transcript = chat.transcript.as_mut().unwrap();
    transcript.status = Status::Failed {
        message: "no session".to_owned(),
        restarts: false,
    };
    chat.draw();
    let told = chat.told().unwrap();
    assert_eq!(told.entries.len(), 2);
    assert!(matches!(told.status, Status::Failed { .. }));
    // Once it tells them itself, that is what is shown.
    chat.transcript = room::tests::busy(0, 2, Phase::Live).transcript;
    chat.draw();
    assert_eq!(chat.told(), chat.transcript.as_ref());
}

#[test]
fn a_replaced_search_is_not_answered_and_the_last_one_is() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, _) = filled(dir.path(), 2);
    for (seq, text) in ["a", "an", "ans", "answ", "answer"].into_iter().enumerate() {
        app.send(&json!({ "search": text, "seq": seq, "id": "find" }));
    }
    app.until("the last search", |app| {
        let last = replies(&app.seen)
            .into_iter()
            .rfind(|answer| answer["reply"] == "find")?;
        (last["seq"] == 4 && last["hits"].as_array()?.len() == 2).then_some(())
    });
}

#[test]
fn a_chat_asleep_is_still_so_when_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = filled(dir.path(), 1);
    {
        let mut state = lock(&app.chats.state);
        state.chat_mut(&ids[0]).unwrap().phase = Phase::Ended(wake::ASLEEP.to_owned());
        state.unsaved = true;
    }
    app.rows("recent");
    lock(&app.chats.state).chats = Vec::<Chat>::new();
    app.ask(json!({ "open_past": ids[0] }));
    assert_eq!(
        lock(&app.chats.state).chats[0].phase,
        Phase::Ended(wake::ASLEEP.to_owned())
    );
}

/// It is the real one from before its agent ran, wherever the link it was
/// started through leads since.
#[cfg(unix)]
#[test]
fn a_chat_opened_again_is_in_the_folder_it_started_in() {
    use std::{fs, os::unix::fs::symlink};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (work, other, link) = (root.join("work"), root.join("other"), root.join("link"));
    fs::create_dir(&work).unwrap();
    fs::create_dir(&other).unwrap();
    symlink(&work, &link).unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let started = app.ask(json!({ "start": "claude", "cwd": link }));
    let id = started["chat"].as_str().unwrap().to_owned();
    app.turn(&id, "Ask", "Answer");
    app.end(&id);
    app.rows("recent");
    fs::remove_file(&link).unwrap();
    symlink(&other, &link).unwrap();
    lock(&app.chats.state).chats = Vec::<Chat>::new();
    app.ask(json!({ "open_past": id }));
    let mut state = lock(&app.chats.state);
    let chat = state.chat_mut(&id).unwrap();
    assert_eq!(Path::new(&chat.cwd), link);
    assert_eq!(chat.folder, Some(work));
}

/// Told that a turn ended and then that nothing runs, both keep the same.
#[test]
fn a_turn_told_twice_is_kept_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let id = app.start();
    let ended = EntryKind::Turn(TurnSummary {
        duration_ms: 1,
        end: TurnEnd::Done,
        ended_ms: None,
        patch: None,
        tokens: None,
    });
    app.hear(&id, vec![user("Hi"), agent("Hello"), ended], Status::Idle);
    app.rows("recent");
    drop(app);
    let db = Db::open(&dir.path().join("chats.sqlite")).unwrap();
    assert_eq!(db.messages(1).unwrap().len(), 2);
}

#[test]
fn what_the_agent_does_not_tell_again_stays_shown() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let id = app.start();
    for (ask, answer) in [("One", "First"), ("Two", "Second"), ("Three", "Third")] {
        app.turn(&id, ask, answer);
    }
    app.rows("recent");
    // The agent starts again and tells the last turn alone.
    {
        let mut state = lock(&app.chats.state);
        let chat = state.chat_mut(&id).unwrap();
        chat.hold_words();
        let mut transcript = Transcript::new("Claude");
        transcript.status = Status::Idle;
        for (n, kind) in [(1, user("Three")), (2, agent("Third"))] {
            transcript.entries.push(Entry {
                id: EntryId(n),
                kind,
            });
        }
        chat.transcript = Some(transcript);
        heard(&mut state, &id, Told::All);
    }
    let said = |app: &App| -> Vec<String> {
        let state = lock(&app.chats.state);
        let told = state.chat(&id).unwrap().told().unwrap();
        super::said::of(told)
            .into_iter()
            .map(|said| said.text)
            .collect()
    };
    let all = ["One", "First", "Two", "Second", "Three", "Third"];
    assert_eq!(said(&app), all);
    app.turn(&id, "Four", "Fourth");
    app.rows("recent");
    assert_eq!(said(&app)[..6], all);
    assert_eq!(said(&app)[6..], ["Four", "Fourth"]);
    // It keeps its own ids, by which a tool's output is asked for.
    {
        let state = lock(&app.chats.state);
        let told = state.chat(&id).unwrap().told().unwrap();
        assert_eq!(told.entries.last().unwrap().id, EntryId(4));
    }
    // It lets go of its start as it goes on: that is brought back too.
    {
        let mut state = lock(&app.chats.state);
        let chat = state.chat_mut(&id).unwrap();
        chat.transcript.as_mut().unwrap().entries.drain(..2);
        heard(&mut state, &id, Told::Cut);
    }
    app.turn(&id, "Five", "Fifth");
    app.rows("recent");
    assert_eq!(said(&app)[..6], all);
    assert_eq!(said(&app)[6..], ["Four", "Fourth", "Five", "Fifth"]);
}

/// The app opens on the chat it was left on: what was said in it is in the
/// first thing shared, before its agent starts and before a window asks.
#[test]
fn the_chat_left_on_is_back_with_its_words_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let (other, id) = (app.start(), app.start());
    app.turn(&other, "Elsewhere", "Nowhere");
    app.turn(&id, "Plan a trip", "To the coast");
    app.send(&json!({ "focus": other }));
    app.send(&json!({ "focus": id }));
    app.rows("recent");
    drop(app);

    let app = App::open(dir.path(), SETTINGS);
    let first = published(&app.seen);
    let chats = first["chats"].as_array().unwrap();
    let back = chats.iter().find(|chat| chat["id"] == id).unwrap();
    assert!(back["view"].to_string().contains("To the coast"), "{back}");
    drop(app);

    // Deleted from the history, nothing of it is left to show.
    let db = Db::open(&dir.path().join("chats.sqlite")).unwrap();
    db.sqlite.execute("DELETE FROM messages", []).unwrap();
    drop(db);
    let app = App::open(dir.path(), SETTINGS);
    assert!(!published(&app.seen).to_string().contains("To the coast"));
}
