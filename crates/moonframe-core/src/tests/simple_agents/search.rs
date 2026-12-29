//! The search of the app Agents: what it asks, lists and opens.
use super::*;

fn type_in(ws: &mut Workspace, words: &str) {
    tell(ws, MAP, &[("query", true.into()), ("value", words.into())]);
}

/// The map open, with its board there.
fn searching(words: &str) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = open();
    let runs = map(&[("board", Data::List(vec!["{}".into()]))]);
    tell(&mut ws, MAP, &[("runs", runs)]);
    ws.send(MAP, MAP, now(Data::Nil));
    type_in(&mut ws, words);
    (dir, ws)
}

/// What the map tells once it searches: one by its title, one by its words.
fn told(detail: Data) -> Data {
    let found = map(&[
        (
            "titled",
            Data::List(vec![row("past:claude:one", "Tidy the index", true)]),
        ),
        ("titled_count", Data::Integer(1)),
        (
            "said",
            Data::List(vec![row("past:claude:two", "Read the links", false)]),
        ),
        ("said_count", Data::Integer(2)),
        ("unlisted", Data::List(vec!["past:claude:three".into()])),
    ]);
    let Data::Map(mut fields) = now(detail).get("now").unwrap().clone() else {
        panic!("no map");
    };
    fields.insert("found".into(), found);
    map(&[("now", Data::Map(fields))])
}

fn answer(id: &Data, session: &str, title: &str, done: bool) -> Data {
    let chat = map(&[
        ("app", "claude".into()),
        ("name", "Claude Code".into()),
        ("session", session.into()),
        ("project", "notes".into()),
        ("title", title.into()),
        ("at", "2026-12-20T10:00:00".into()),
        ("updated", Data::Integer(1)),
        ("before", "rebuild the ".into()),
        ("found", "index".into()),
        ("after", " by night".into()),
    ]);
    map(&[
        ("reply", id.clone()),
        ("action", "find".into()),
        ("ok", true.into()),
        ("rows", Data::List(vec![chat])),
        ("looked", Data::Integer(3)),
        ("total", Data::Integer(9)),
        ("today", "2026-12-27".into()),
        ("done", done.into()),
    ])
}

fn state(ws: &Workspace) -> Data {
    ws.slot(MAP).unwrap().state().unwrap().unwrap()
}

#[test]
fn it_looks_in_what_was_said_once_there_are_two_letters() {
    let (_dir, mut ws) = searching("i");
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != "past"));
    type_in(&mut ws, "index");
    let find = asked(&mut ws, "past");
    assert_eq!(find.get("words"), Some(&"index".into()));
    assert_eq!(find.get("days"), Some(&Data::Integer(3)));
    let old = find.get("id").unwrap().clone();
    type_in(&mut ws, "index n");
    let id = asked_last(&mut ws).get("id").unwrap().clone();
    // An answer to what was typed before is dropped.
    ws.send(MAP, MAP, answer(&old, "two", "Read the links", true));
    ws.send(MAP, MAP, told(Data::Nil));
    let lists = format!("{:?}", ws.slot(MAP).unwrap().view().unwrap());
    assert!(!lists.contains("rebuild the"), "{lists}");
    ws.send(MAP, MAP, answer(&id, "two", "Read the links", false));
    // All of it, as an outline leaves out what is in a row.
    let lists = format!("{:?}", ws.slot(MAP).unwrap().view().unwrap());
    for text in [
        "In titles and projects",
        "In what was said",
        "rebuild the index by night",
        "3 of 9",
    ] {
        assert!(lists.contains(text), "no {text} in {lists}");
    }
    assert!(!drawn(&ws).contains("Working"), "{}", drawn(&ws));
    // Emptied, it stops looking and the lists are back.
    tell(&mut ws, MAP, &[("find", "clear".into())]);
    assert_eq!(asked(&mut ws, "past").get("stop"), Some(&true.into()));
    ws.send(MAP, MAP, now(Data::Nil));
    assert!(drawn(&ws).contains("Working"), "{}", drawn(&ws));
}

/// The last question to `past`, after others.
fn asked_last(ws: &mut Workspace) -> Data {
    let mut asked = ws.take_outbox();
    asked.retain(|(to, ..)| to == "past");
    asked.pop().unwrap().2
}

#[test]
fn the_arrows_pick_one_and_return_carries_it_on() {
    let (_dir, mut ws) = searching("index");
    ws.send(MAP, MAP, told(Data::Nil));
    ws.take_outbox();
    let press = |ws: &mut Workspace, key: &str| tell(ws, MAP, &[("find", key.into())]);
    // The first Return only picks: nothing goes on unseen.
    press(&mut ws, "go");
    assert_eq!(state(&ws).get("selected"), Some(&"past:claude:one".into()));
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != "past"));
    assert!(drawn(&ws).contains("Carry On Here"), "{}", drawn(&ws));
    press(&mut ws, "down");
    press(&mut ws, "down");
    press(&mut ws, "go");
    let on = asked(&mut ws, "past");
    let on = on.get("carry_on").unwrap();
    assert_eq!(on.get("session"), Some(&"two".into()));
}

#[test]
fn one_opens_on_where_the_words_were_said() {
    let (_dir, mut ws) = searching("index");
    ws.take_outbox();
    tell(&mut ws, MAP, &[("open", "past:claude:two".into())]);
    let read = asked(&mut ws, "past");
    assert_eq!(read.get("words"), Some(&"index".into()));
    let one = map(&[
        ("row", row("past:claude:two", "Read the links", false)),
        ("seconds", Data::Integer(3000)),
        ("started", "Thu 8:00 PM".into()),
        ("messages", Data::Integer(0)),
        ("children", Data::List(Vec::new())),
        ("children_count", Data::Integer(0)),
        ("with", Data::List(Vec::new())),
    ]);
    ws.send(MAP, MAP, told(one));
    let message = |user: bool, text: &str, marks: Data| {
        map(&[
            ("user", user.into()),
            ("text", text.into()),
            ("marks", marks),
        ])
    };
    let mark = |from: i64, to: i64| {
        Data::List(vec![Data::List(vec![
            Data::Integer(from),
            Data::Integer(to),
        ])])
    };
    // Far into a long message, only what is around it shows.
    let long = format!("{}index at last", "é ".repeat(400));
    let messages = vec![
        message(true, "the very first", Data::Nil),
        message(true, "is it slow?", Data::Nil),
        message(false, &long, mark(801, 805)),
        message(true, "good", Data::Nil),
    ];
    let page = map(&[
        ("reply", read.get("id").unwrap().clone()),
        ("ok", true.into()),
        ("messages", Data::List(messages)),
    ]);
    ws.send(MAP, MAP, page);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let lines = drawn(&ws);
    for text in ["Where it was said", "is it slow?", "index at last", "good"] {
        assert!(lines.contains(text), "no {text} in {lines}");
    }
    assert!(!lines.contains("the very first"), "{lines}");
    assert!(!lines.contains(&"é ".repeat(200)), "{lines}");
    // Back to what it found, with it still picked.
    tell(&mut ws, MAP, &[("find", "clear".into())]);
    assert!(drawn(&ws).contains("In titles and projects"));
    assert_eq!(state(&ws).get("selected"), Some(&"past:claude:two".into()));
}

#[test]
fn older_chats_are_listed_once_asked_for() {
    let (_dir, mut ws) = searching("index");
    let id = asked(&mut ws, "past").get("id").unwrap().clone();
    ws.send(MAP, MAP, told(Data::Nil));
    ws.send(MAP, MAP, answer(&id, "two", "Read the links", true));
    assert!(drawn(&ws).contains("Search Older Chats"), "{}", drawn(&ws));
    tell(&mut ws, MAP, &[("older", true.into())]);
    let find = asked(&mut ws, "past");
    assert_eq!(find.get("days"), None);
    let id = find.get("id").unwrap();
    ws.send(MAP, MAP, answer(id, "two", "Read the links", false));
    assert!(!drawn(&ws).contains("Older chats"), "it is listed above");
    ws.send(MAP, MAP, answer(id, "old", "Sort the attic", true));
    let lines = drawn(&ws);
    assert!(
        lines.contains("Older chats") && lines.contains("Sort the attic"),
        "{lines}"
    );
    tell(&mut ws, MAP, &[("open", "past:claude:old".into())]);
    ws.take_outbox();
    assert!(drawn(&ws).contains("Carry On Here"), "{}", drawn(&ws));
}

#[test]
fn what_is_listed_takes_no_place_among_the_older_chats() {
    let (_dir, mut ws) = searching("index");
    let id = asked(&mut ws, "past").get("id").unwrap().clone();
    ws.send(MAP, MAP, told(Data::Nil));
    // The days it looks in go back a little further than the map's.
    for session in ["two", "three", "early"] {
        ws.send(MAP, MAP, answer(&id, session, "Read the links", false));
    }
    ws.send(MAP, MAP, answer(&id, "two", "Read the links", true));
    tell(&mut ws, MAP, &[("older", true.into())]);
    let id = asked(&mut ws, "past").get("id").unwrap().clone();
    // As many as the list takes, all of them on the map.
    for session in ["two", "three"].repeat(50) {
        ws.send(MAP, MAP, answer(&id, session, "Read the links", false));
    }
    // One found before that the map does not count is not lost.
    ws.send(MAP, MAP, answer(&id, "early", "Sweep the yard", false));
    assert!(drawn(&ws).contains("Sweep the yard"), "{}", drawn(&ws));
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != "past"));
    ws.send(MAP, MAP, answer(&id, "old", "Sort the attic", true));
    assert!(drawn(&ws).contains("Sort the attic"), "{}", drawn(&ws));
}

#[test]
fn only_the_shell_gives_the_field_the_keyboard() {
    let (_dir, mut ws) = searching("");
    tell(&mut ws, MAP, &[("find", "left".into())]);
    let ask = map(&[("app", "agents".into()), ("query", true.into())]);
    ws.send("window-1", "topic:shell/find", ask);
    assert_eq!(state(&ws).get("focus"), Some(&false.into()));
    // Nor does a value of another shape break it.
    ws.send(SHELL, "topic:shell/find", "agents".into());
    assert_eq!(state(&ws).get("focus"), Some(&false.into()));
}

#[test]
fn nothing_searched_or_found_is_kept_in_what_is_saved() {
    let (_dir, mut ws) = searching("index");
    let id = asked(&mut ws, "past").get("id").unwrap().clone();
    ws.send(MAP, MAP, answer(&id, "two", "Read the links", true));
    let saved = format!("{:?}", state(&ws));
    for text in ["index", "Read the links", "rebuild"] {
        assert!(!saved.contains(text), "{text} in {saved}");
    }
}

#[test]
fn the_shells_find_goes_to_the_map_while_it_is_open() {
    let (_dir, mut ws) = searching("");
    tell(&mut ws, MAP, &[("find", "left".into())]);
    ws.send(SHELL, SHELL, "find".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(state(&ws).get("focus"), Some(&true.into()));
}
