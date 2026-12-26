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
