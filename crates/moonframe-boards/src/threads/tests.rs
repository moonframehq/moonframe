use {super::*, crate::board::Change};

const ANN: &str = "app/window-1~main-agent";
const BOB: &str = "app/window-2~main-agent";

/// Two shapes on one page, one on another.
fn board() -> Board {
    let mut board = Board::new("b", "Plan", "diagram");
    let shape = |id: &str, page: &str| {
        json!({ "op": "put", "id": id, "kind": "shape", "fields":
            { "page": page, "kind": "box", "x": 0, "y": 0, "w": 9, "h": 9 } })
    };
    let page =
        |id: &str| json!({ "op": "put", "id": id, "kind": "page", "fields": { "title": id } });
    let ops = json!([
        page("p"),
        page("q"),
        shape("a", "p"),
        shape("b", "p"),
        shape("c", "q")
    ]);
    let change: Change =
        serde_json::from_value(json!({ "id": "1", "by": ANN, "seen": 0, "ops": ops })).unwrap();
    board.apply(&change).unwrap();
    board
}

/// Says it, as the host does: the thread, or why not.
fn say(board: &mut Board, by: &str, note: Value) -> Result<Value, String> {
    let id = format!("{}-{by}", board.revision());
    say_as(board, by, &id, note)
}

fn say_as(board: &mut Board, by: &str, id: &str, note: Value) -> Result<Value, String> {
    let note = serde_json::from_value(note).unwrap();
    let noted = board.threads.draft(board, by, id, note);
    let noted = noted.map_err(|refused| refused.why)?;
    let shown = noted.thread.shown();
    if noted.new {
        board.note(noted);
    }
    Ok(shown)
}

fn begin(about: &[&str]) -> Value {
    json!({ "do": "begin", "about": about, "title": "Clash", "text": "These two clash." })
}

fn reply(text: &str) -> Value {
    json!({ "do": "reply", "thread": 1, "text": text })
}

#[test]
fn after_two_replies_each_it_is_the_users_whose_word_goes_back_to_agents() {
    let mut board = board();
    assert_eq!(
        say(&mut board, ANN, begin(&["a", "b"])).unwrap()["state"],
        "open"
    );
    for text in ["one", "two"] {
        say(&mut board, BOB, reply(text)).unwrap();
        assert_eq!(say(&mut board, ANN, reply(text)).unwrap()["thread"], 1);
    }
    let now = &board.threads.all[&1];
    assert_eq!(now.state, State::Yours);
    // Nobody but the user goes on, or ends it.
    let settle = json!({ "do": "settle", "thread": 1, "text": "Mine stays." });
    for by in [ANN, BOB] {
        assert!(
            say(&mut board, by, reply("three"))
                .unwrap_err()
                .contains("user's")
        );
        assert!(
            say(&mut board, by, settle.clone())
                .unwrap_err()
                .contains("user's")
        );
    }
    assert_eq!(
        say(&mut board, YOU, reply("Keep a.")).unwrap()["state"],
        "answered"
    );
    // They have a say again, and settle it.
    assert_eq!(
        say(&mut board, BOB, reply("Doing so.")).unwrap()["state"],
        "open"
    );
    assert_eq!(
        say(&mut board, BOB, settle.clone()).unwrap()["state"],
        "settled"
    );
    for by in [ANN, YOU] {
        assert!(
            say(&mut board, by, reply("More"))
                .unwrap_err()
                .contains("settled")
        );
    }
}

#[test]
fn one_agent_alone_does_not_go_on_for_ever() {
    let mut board = board();
    say(&mut board, ANN, begin(&["a"])).unwrap();
    say(&mut board, ANN, reply("one")).unwrap();
    assert_eq!(say(&mut board, ANN, reply("two")).unwrap()["state"], "open");
    assert!(
        say(&mut board, ANN, reply("three"))
            .unwrap_err()
            .contains("choices")
    );
    let offer = |choices: &[&str]| json!({ "do": "offer", "thread": 1, "text": "Which?", "choices": choices });
    for bad in [&["One"][..], &["One", "One"], &["One", "Two\nlines"], &[
        "1", "2", "3", "4", "5",
    ]] {
        assert!(say(&mut board, ANN, offer(bad)).is_err(), "{bad:?}");
    }
    let asked = say(&mut board, ANN, offer(&["Hold", "Pack"])).unwrap();
    assert_eq!(
        (&asked["state"], &asked["choices"]),
        (&json!("yours"), &json!(["Hold", "Pack"]))
    );
    let answered = say(&mut board, YOU, reply("Hold")).unwrap();
    assert_eq!(answered["choices"], json!([]));
}

#[test]
fn it_is_about_shapes_of_one_page() {
    let mut board = board();
    for bad in [&[][..], &["none"], &["p"], &["a", "c"]] {
        assert!(say(&mut board, ANN, begin(bad)).is_err(), "{bad:?}");
    }
    let long = json!({ "do": "begin", "about": ["a"], "title": "x", "text": "y".repeat(TEXT + 1) });
    assert!(say(&mut board, ANN, long).is_err());
    let revision = board.revision();
    let thread = say_as(&mut board, ANN, "same", begin(&["a", "b"])).unwrap();
    assert_eq!(
        (&thread["page"], board.revision()),
        (&json!("p"), revision + 1)
    );
    // Sent twice, it is said once.
    say_as(&mut board, ANN, "same", begin(&["a", "b"])).unwrap();
    assert_eq!(
        (board.threads.all.len(), board.revision()),
        (1, revision + 1)
    );
}

#[test]
fn a_reader_gets_what_changed_and_undo_leaves_what_was_said() {
    let mut board = board();
    say(&mut board, ANN, begin(&["a"])).unwrap();
    let seen = board.revision();
    say(
        &mut board,
        BOB,
        json!({ "do": "begin", "about": ["b"], "title": "Two", "text": "Why?" }),
    )
    .unwrap();
    let read = board.read(Some(seen));
    assert_eq!(read["threads"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&read["threads"][0]["thread"], &read["all_threads"]),
        (&json!(2), &json!([1, 2]))
    );
    assert_eq!(board.read(None)["threads"].as_array().unwrap().len(), 2);
    assert_eq!(board.threads.news(ANN, 0).len(), 1);
    // Its shape goes with the drawing taken back; the thread stays.
    let undone = board.undo(ANN, "back", false).unwrap();
    let crate::board::Drafted::New(draft) = undone else {
        panic!("undone before");
    };
    board.keep(draft);
    assert!(board.there("a").is_none());
    assert_eq!(board.threads.all.len(), 2);
}

#[test]
fn settled_ones_make_room_and_open_ones_do_not() {
    let mut board = board();
    for _ in 0..MOST {
        say(&mut board, ANN, begin(&["a"])).unwrap();
    }
    assert!(
        say(&mut board, ANN, begin(&["a"]))
            .unwrap_err()
            .contains("settle some")
    );
    say(&mut board, YOU, json!({ "do": "settle", "thread": 3 })).unwrap();
    let next = say(&mut board, ANN, begin(&["a"])).unwrap();
    assert_eq!(next["thread"], MOST + 1);
    assert!(!board.threads.all.contains_key(&3) && board.threads.all.len() == MOST);
}

#[test]
fn one_as_long_as_can_be_still_ends() {
    let mut board = board();
    say(&mut board, ANN, begin(&["a"])).unwrap();
    while board.threads.all[&1].said.len() < MOST_KEPT {
        say(&mut board, YOU, reply("And?")).unwrap();
    }
    let refused = say(&mut board, YOU, reply("And?")).unwrap_err();
    assert!(refused.contains("too long"), "{refused}");
    let settle = json!({ "do": "settle", "thread": 1 });
    let settled = say(&mut board, YOU, settle).unwrap();
    assert_eq!(settled["state"], "settled");
    assert_eq!(board.threads.all[&1].said.len(), MOST_KEPT);
}

#[test]
fn a_word_the_user_agreed_to_is_void_once_more_was_said() {
    let mut board = board();
    say(&mut board, ANN, begin(&["a"])).unwrap();
    say(&mut board, BOB, reply("No.")).unwrap();
    for note in ["reply", "settle"] {
        let note = json!({ "do": note, "thread": 1, "text": "Yes", "after": 1 });
        let refused = say(&mut board, YOU, note).unwrap_err();
        assert!(refused.contains("more was said"), "{refused}");
    }
    let note = json!({ "do": "reply", "thread": 1, "text": "Yes", "after": 2 });
    assert_eq!(say(&mut board, YOU, note).unwrap()["state"], "answered");
}
