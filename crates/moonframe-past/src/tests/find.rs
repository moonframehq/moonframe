//! Finding chats, wherever they were had, and reading one.

use {super::*, moonframe_providers::Handle};

/// All that `find` with `message` says, its rows in one.
fn found(home: &Path, message: Value) -> Value {
    let mut list = list(home);
    let mut find = Find::new(&message, &list).unwrap();
    let mut rows = Vec::new();
    loop {
        let step = find.step(&mut list);
        let Some(mut says) = step.says else {
            continue;
        };
        rows.append(says["rows"].as_array_mut().unwrap());
        if step.done {
            says["rows"] = json!(rows);
            return says;
        }
    }
}

#[test]
fn words_are_found_in_what_was_said_to_every_agent() {
    let home = home();
    for (words, session, around) in [
        ("kyoto FIRST", "claude-1", ["**", "Kyoto", "** first."]),
        ("waits", "codex-1", ["It ", "waits", " now."]),
        ("harbor", "copilot-1", ["", "Harbor", "."]),
        ("dinners", "gemini-1", ["Five ", "dinners", "."]),
        ("outage", "pi-1", ["Open with the ", "outage", "."]),
        ("groceries", "open-1", ["", "Groceries", " rose."]),
    ] {
        let found = found(home.path(), json!({ "find": true, "words": words }));
        assert_eq!(column(&found, "session"), [session], "{words}");
        let row = &found["rows"][0];
        assert_eq!([&row["before"], &row["found"], &row["after"]], around);
        assert_eq!((&found["looked"], &found["total"]), (&json!(6), &json!(6)));
    }
    // Neither what an app or an agent wrote for itself, nor half the words.
    for words in [
        "Caveat",
        "environment_context",
        "queue-operation",
        "kyoto harbor",
    ] {
        let found = found(home.path(), json!({ "find": true, "words": words }));
        assert_eq!(column(&found, "session"), [""; 0], "{words}");
    }
}

/// Whoever asked can then end it, though it finds nothing.
#[test]
fn a_find_says_how_far_back_it_got_without_a_match() {
    let home = home();
    let every = found(home.path(), json!({ "find": true }));
    let oldest = every["rows"].as_array().unwrap().last().unwrap();
    let none = found(
        home.path(),
        json!({ "find": true, "words": "kyoto harbor" }),
    );
    assert_eq!(column(&none, "session"), [""; 0]);
    assert!(none["reached_at"].is_i64());
    assert_eq!(none["reached_at"], oldest["updated"]);
}

#[test]
fn a_find_keeps_to_the_days_agents_projects_and_titles_asked() {
    let home = home();
    let sessions = |message: Value| column(&found(home.path(), message), "session");
    assert_eq!(sessions(json!({ "find": true })).len(), 6);
    assert_eq!(
        sessions(json!({ "find": true, "apps": ["pi", "codex"] })),
        ["codex-1", "pi-1"]
    );
    assert_eq!(sessions(json!({ "find": true, "title": "TRIP" })), [
        "claude-1"
    ]);
    assert_eq!(sessions(json!({ "find": true, "project": "ote" })).len(), 6);
    assert_eq!(
        sessions(json!({ "find": true, "project": "shop" })),
        [""; 0]
    );
    assert_eq!(
        sessions(json!({ "find": true, "to": "2001-01-01" })),
        [""; 0]
    );
    assert_eq!(
        sessions(json!({ "find": true, "from": "2001-01-01" })).len(),
        6
    );
    write(
        home.path(),
        ".pi/agent/sessions/--notes--/old.jsonl",
        "{}",
        9 * 24 * 60,
    );
    assert_eq!(
        found(home.path(), json!({ "days": 7 }))["total"]
            .as_u64()
            .unwrap()
            % 6,
        0
    );
    assert_eq!(found(home.path(), json!({ "days": 30 }))["total"], 7);
    let list = list(home.path());
    assert!(Find::new(&json!({ "from": "monday" }), &list).is_err());
}

#[test]
fn a_chat_is_read_whole_and_counted() {
    let home = home();
    let mut list = list(home.path());
    for (app, session, first, last) in [
        (
            "claude",
            "claude-1",
            "Plan the Japan trip\nTen days",
            "**Kyoto** first.",
        ),
        ("codex", "codex-1", "Fix the login test", "It waits now."),
        ("copilot", "copilot-1", "Name the release", "Harbor."),
        ("gemini", "gemini-1", "Meals for the week", "Five dinners."),
        ("pi", "pi-1", "Outline the talk", "Open with the outage."),
        ("opencode", "open-1", "Spending by month", "Groceries rose."),
    ] {
        let one = json!({ "app": app, "session": session });
        let read = list.read(&json!({ "read": one, "words": "THE" })).unwrap();
        assert_eq!(read["messages"][0]["text"], first, "{app}: {read}");
        assert_eq!(read["messages"][1]["text"], last, "{app}");
        assert_eq!(
            (
                &read["messages"][0]["user"],
                &read["messages"][1]["user"],
                &read["count"]
            ),
            (&json!(true), &json!(false), &json!(2)),
            "{app}"
        );
        let name = format!("{app}:{session}");
        let mut count = Count::new(&json!({ "count": [name, "claude:gone", "x"] }), &list);
        let counts = std::iter::from_fn(|| Some(count.step(&mut list)))
            .find_map(|step| step.says)
            .unwrap();
        assert_eq!(counts["counts"], json!({ name: 2 }));
        // Once counted, a list has it.
        let mut find = Find::new(&json!({ "apps": [app] }), &list).unwrap();
        assert_eq!(find.step(&mut list).says.unwrap()["rows"][0]["messages"], 2);
    }
    // Only a chat that a list has: never a file by its name.
    for one in [
        json!({ "app": "claude", "session": "../claude-1" }),
        json!({ "app": "claude", "session": "codex-1" }),
        json!({ "app": "opencode", "session": "archived" }),
    ] {
        assert!(list.read(&json!({ "read": one })).is_err());
    }
}

#[test]
fn a_components_find_is_answered_and_a_newer_one_ends_it() {
    let home = home();
    let (seen, events) = watch();
    let settings = json!({ "readers": ["shell"], "components": ["window-*/chats-window"] });
    let settings = moonframe_providers::from_json(&settings).unwrap();
    let host = Handle::new("past", Path::new("."), settings, events);
    let mut past = Past::default();
    past.home = Some(home.path().to_owned());
    past.start(&host).unwrap();
    let mut ask = |from: &str, message: Value| {
        past.receive(
            &host,
            from,
            moonframe_providers::from_json(&message).unwrap(),
        );
    };
    let view = "window-1#shown/chats-window#c";
    for (id, from) in [
        ("w", "window-1"),
        ("o", "window-1/other#c"),
        ("d", "window-1/other#c/chats-window#c"),
        ("r", "received:x/chats-window#c"),
    ] {
        ask(from, json!({ "find": true, "id": id }));
        assert_eq!(answered(&seen, id)["ok"], false, "{from}");
    }
    ask(view, json!({ "find": true, "id": "all" }));
    assert_eq!(answered(&seen, "all")["ok"], true);
    // It reads what was said, and the shell alone hears of one to go on with.
    let one = json!({ "app": "pi", "session": "pi-1" });
    ask(view, json!({ "read": one, "id": "read" }));
    assert_eq!(answered(&seen, "read")["count"], 2);
    ask(view, json!({ "carry_on": one, "id": "on" }));
    assert_eq!(answered(&seen, "on")["ok"], true);
    let told = seen.lock().unwrap().iter().find_map(|event| match event {
        Event::Sent { to, msg, .. } if to == "shell" => Some(to_json(msg)),
        _ => None,
    });
    let told = told.unwrap();
    assert_eq!(told["carry_on"]["title"], "Outline the talk");
    assert_eq!(told["carry_on"]["cwd"], json!(home.path().join("notes")));
}

/// Rows scrolled into sight ask before those that were are all counted.
#[test]
fn a_newer_count_joins_one_that_is_not_done() {
    let home = home();
    let mut list = list(home.path());
    let mut count = Count::new(&json!({ "count": ["claude:claude-1", "pi:pi-1"] }), &list);
    count.step(&mut list);
    count.add(&json!({ "count": ["codex:codex-1", "pi:pi-1", "gemini:gemini-1"] }));
    let mut counts = json!({});
    loop {
        let step = count.step(&mut list);
        if let Some(mut says) = step.says {
            let says = says["counts"].as_object_mut().unwrap();
            counts.as_object_mut().unwrap().append(says);
        }
        if step.done {
            break;
        }
    }
    let all =
        json!({ "claude:claude-1": 2, "codex:codex-1": 2, "gemini:gemini-1": 2, "pi:pi-1": 2 });
    assert_eq!(counts, all);
}

/// In the provider too, however the questions come.
#[test]
fn every_count_a_component_asks_for_is_told() {
    let home = home();
    let (seen, events) = watch();
    let settings = json!({ "components": ["window-*/chats-window"] });
    let settings = moonframe_providers::from_json(&settings).unwrap();
    let host = Handle::new("past", Path::new("."), settings, events);
    let mut past = Past::default();
    past.home = Some(home.path().to_owned());
    past.start(&host).unwrap();
    let names = [
        "claude:claude-1",
        "codex:codex-1",
        "copilot:copilot-1",
        "gemini:gemini-1",
        "pi:pi-1",
    ];
    for name in names {
        let message = moonframe_providers::from_json(&json!({ "count": [name] })).unwrap();
        past.receive(&host, "window-1/chats-window#c", message);
    }
    let counted = || -> std::collections::BTreeSet<String> {
        let seen = seen.lock().unwrap();
        let told = seen.iter().filter_map(|event| match event {
            Event::Sent { msg, .. } => Some(to_json(msg)),
            _ => None,
        });
        told.filter_map(|msg| {
            Some(
                msg["counts"]
                    .as_object()?
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect()
    };
    let started = Instant::now();
    while counted().len() < names.len() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{:?}",
            counted()
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert!(counted().iter().eq(names));
}

/// How long looking through all of this computer's chats takes, told in
/// numbers only:
/// `cargo test -p moonframe-past --release find_cost -- --ignored --nocapture`.
#[test]
#[ignore = "reads the user's own chats"]
fn find_cost() {
    let home = std::env::home_dir().unwrap();
    let mut list = list(&home);
    for (name, message) in [
        ("listed", json!({})),
        ("listed again", json!({})),
        ("a word nobody said", json!({ "words": "zqzqzq" })),
        ("a common word", json!({ "words": "redirect" })),
    ] {
        let started = Instant::now();
        let mut find = Find::new(&message, &list).unwrap();
        let (mut first, mut rows, mut longest) = (None, 0, Duration::ZERO);
        loop {
            let one = Instant::now();
            let step = find.step(&mut list);
            longest = longest.max(one.elapsed());
            if let Some(says) = &step.says {
                rows += says["rows"].as_array().unwrap().len();
                first.get_or_insert(started.elapsed());
            }
            if step.done {
                break;
            }
        }
        println!(
            "{name}: {rows} rows, first told after {:?}, all in {:?}, longest chat {longest:?}",
            first.unwrap(),
            started.elapsed()
        );
    }
}
