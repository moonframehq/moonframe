//! The names the user gives chats.

use super::*;

/// The agent of the chat `id` calls its session `title`.
fn call(app: &App, id: &str, title: &str) {
    let mut state = lock(&app.chats.state);
    let chat = state.chat_mut(id).unwrap();
    chat.transcript.as_mut().unwrap().session =
        serde_json::from_value(json!({ "id": "s", "title": title })).unwrap();
    heard(&mut state, id, Told::Other);
}

fn shown(app: &App, id: &str) -> Value {
    let chats = app.loaded();
    let chat = chats.iter().find(|chat| chat["id"] == id);
    chat.map_or(Value::Null, |chat| chat["view"]["title"].clone())
}

#[test]
fn a_name_stays_over_the_agent_s_title_until_it_is_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::open(dir.path(), SETTINGS);
    let id = app.start();
    app.turn(&id, "Plan three days", "Start in Alfama");
    call(&app, &id, "Trip planning");
    assert_eq!(app.row(&id)["title"], "Trip planning");
    let about = app.ask(json!({ "about_chat": id }));
    assert_eq!(
        (&about["named"], &about["title"]),
        (&json!(false), &json!("Trip planning"))
    );

    let named = app.ask(json!({ "rename_chat": id, "name": "  Lisbon\n in May " }));
    assert_eq!(
        (&named["title"], &named["named"]),
        (&json!("Lisbon in May"), &json!(true))
    );
    assert_eq!(shown(&app, &id), "Lisbon in May");
    // The agent thinks of another, and another turn is kept.
    call(&app, &id, "Three days in Lisbon");
    app.turn(&id, "And the food?", "Sardines");
    assert_eq!(app.row(&id)["title"], "Lisbon in May");
    assert_eq!(shown(&app, &id), "Lisbon in May");
    let hits = |app: &mut App, words: &str| {
        let found = app.ask(json!({ "search": words }));
        found["hits"].as_array().unwrap().len()
    };
    assert_eq!(hits(&mut app, "may"), 1);

    let back = app.ask(json!({ "rename_chat": id, "name": " " }));
    assert_eq!(
        (&back["title"], &back["named"]),
        (&json!("Three days in Lisbon"), &json!(false))
    );
    assert_eq!(shown(&app, &id), "Three days in Lisbon");
    assert_eq!(hits(&mut app, "may"), 0);
}

#[test]
fn a_name_is_there_at_the_next_launch_and_in_a_chat_that_was_not_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = filled(dir.path(), 6);
    for id in [&ids[0], &ids[5]] {
        let name = format!("Named {id}");
        let answer = app.ask(json!({ "rename_chat": id, "name": name }));
        assert_eq!(answer["ok"], true, "{answer}");
    }
    drop(app);
    let mut app = App::open(dir.path(), SETTINGS);
    assert_eq!(shown(&app, &ids[5]), format!("Named {}", ids[5]));
    assert_eq!(shown(&app, &ids[0]), Value::Null);
    app.ask(json!({ "open_past": ids[0] }));
    assert_eq!(shown(&app, &ids[0]), format!("Named {}", ids[0]));
}

#[test]
fn a_name_taken_back_in_a_chat_opened_again_shows_its_own_title_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = filled(dir.path(), 6);
    let id = &ids[0];
    app.ask(json!({ "rename_chat": id, "name": "Mine" }));
    drop(app);
    let db = rusqlite::Connection::open(dir.path().join("chats.sqlite")).unwrap();
    db.execute("UPDATE chats SET session = 's' WHERE id = ?", [id])
        .unwrap();
    drop(db);
    let mut app = App::open(dir.path(), SETTINGS);
    app.ask(json!({ "open_past": id }));
    assert_eq!(shown(&app, id), "Mine");
    // Its agent does not run, so nothing else says what it is called.
    app.ask(json!({ "rename_chat": id, "name": "" }));
    assert_eq!(shown(&app, id), "Ask number0");
}

#[test]
fn only_a_chat_there_is_takes_a_name() {
    let dir = tempfile::tempdir().unwrap();
    let (mut app, ids) = filled(dir.path(), 1);
    assert_eq!(
        app.ask(json!({ "rename_chat": "none", "name": "A" }))["ok"],
        false
    );
    assert_eq!(app.ask(json!({ "rename_chat": ids[0] }))["ok"], false);
    assert_eq!(app.ask(json!({ "about_chat": "none" }))["ok"], false);
    // One that has no title of its agent's goes back to how it began.
    let first = app.row(&ids[0])["title"].clone();
    app.ask(json!({ "rename_chat": ids[0], "name": "A" }));
    app.ask(json!({ "rename_chat": ids[0], "name": "" }));
    assert_eq!(app.row(&ids[0])["title"], first);
}

#[test]
fn a_loaded_chat_says_its_name_before_its_words_are_there() {
    let mut chat = Chat::starting("a".into(), "shell".into(), "claude".into(), "/".into());
    assert!(crate::project::record(&chat).get("name").is_none());
    chat.past.name = Some("Mine".into());
    assert!(chat.told().is_none());
    assert_eq!(crate::project::record(&chat)["name"], "Mine");
}
