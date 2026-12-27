use {super::*, std::path::Path};

fn ask(kept: &mut Kept, asked: Value) -> Value {
    let asked = Asked::deserialize(&asked).unwrap();
    kept.answer(asked)
        .map_err(|refused| refused.json())
        .unwrap()
}

#[test]
fn boards_used_long_ago_are_in_the_file_alone() {
    let mut kept = Kept {
        store: Some(Store::open(Path::new(":memory:")).unwrap()),
        ..Kept::default()
    };
    let names = ["one", "two", "three"];
    for name in names {
        ask(
            &mut kept,
            json!({ "ask": "make", "title": name, "kind": "diagram", "chat": "c" }),
        );
        let ops = json!([{ "op": "put", "id": "p", "kind": "page", "fields": { "title": name } }]);
        ask(
            &mut kept,
            json!({ "ask": "change", "board": name, "id": "1", "by": "ann", "ops": ops }),
        );
    }
    let size = |kept: &Kept, name: &str| kept.boards[name].1.size();
    // The log counts too.
    assert!(size(&kept, "three") > kept.boards["three"].1.read(None)["items"].to_string().len());
    // One used again is no longer the oldest.
    ask(&mut kept, json!({ "ask": "read", "board": "one" }));
    let most = size(&kept, "one") + size(&kept, "three");
    kept.let_go(most);
    assert_eq!(kept.boards.keys().collect::<Vec<_>>(), ["one", "three"]);
    // Whoever waits for one does not have it read again.
    assert_eq!(kept.revision("two").unwrap(), Some(1));
    assert_eq!(kept.revision("none").unwrap(), None);
    assert!(!kept.boards.contains_key("two"));
    // It is as it was, and so is what can be undone.
    let read = ask(&mut kept, json!({ "ask": "read", "board": "two" }));
    assert_eq!(read["items"][0]["fields"]["title"], "two");
    ask(
        &mut kept,
        json!({ "ask": "undo", "board": "two", "id": "2", "by": "ann" }),
    );
    let read = ask(&mut kept, json!({ "ask": "read", "board": "two" }));
    assert_eq!(read["items"], json!([]));
    // The one in use stays, whatever it takes.
    kept.let_go(0);
    assert_eq!(kept.boards.keys().collect::<Vec<_>>(), ["two"]);
}

#[test]
fn what_was_said_is_in_the_file_with_the_board() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("boards.sqlite");
    let open = || Kept {
        store: Some(Store::open(&file).unwrap()),
        ..Kept::default()
    };
    let mut kept = open();
    let ops = json!([
        { "op": "put", "id": "p", "kind": "page", "fields": { "title": "One" } },
        { "op": "put", "id": "a", "kind": "shape", "fields":
            { "page": "p", "kind": "box", "x": 0, "y": 0, "w": 9, "h": 9 } },
    ]);
    let note = |id: &str, by: &str, note: Value| json!({ "ask": "note", "board": "plan", "id": id, "by": by, "note": note });
    for asked in [
        json!({ "ask": "make", "title": "Plan", "kind": "diagram", "chat": "c" }),
        json!({ "ask": "change", "board": "plan", "id": "1", "by": "ann", "ops": ops }),
        note(
            "2",
            "ann",
            json!({ "do": "begin", "about": ["a"], "title": "Size", "text": "Big?" }),
        ),
        note(
            "3",
            "you",
            json!({ "do": "reply", "thread": 1, "text": "No." }),
        ),
    ] {
        ask(&mut kept, asked);
    }
    let read = |kept: &mut Kept| ask(kept, json!({ "ask": "read", "board": "plan" }));
    let before = read(&mut kept);
    assert_eq!(
        (&before["revision"], &before["threads"][0]["state"]),
        (&json!(3), &json!("answered"))
    );
    drop(kept);
    let mut kept = open();
    assert_eq!(read(&mut kept), before);
    // Only those that changed since are told, and the next has a new number.
    let news = ask(
        &mut kept,
        json!({ "ask": "read", "board": "plan", "since": 3 }),
    );
    assert_eq!(
        (&news["threads"], &news["all_threads"]),
        (&json!([]), &json!([1]))
    );
    let next = json!({ "do": "begin", "about": ["a"], "title": "Name", "text": "Which?" });
    assert_eq!(
        ask(&mut kept, note("4", "ann", next))["thread"]["thread"],
        2
    );
}
