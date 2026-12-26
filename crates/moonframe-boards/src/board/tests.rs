use {super::*, serde_json::json};

fn change(by: &str, seen: u64, ops: Value) -> Change {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let id = COUNT.fetch_add(1, Ordering::Relaxed).to_string();
    serde_json::from_value(json!({ "id": id, "by": by, "seen": seen, "ops": ops })).unwrap()
}

fn shape(id: &str, x: i64) -> Value {
    json!({ "op": "put", "id": id, "kind": "shape",
        "fields": { "page": "p", "kind": "box", "x": x, "y": 0, "w": 100, "h": 40, "label": id } })
}

fn link(id: &str, from: &str, to: &str) -> Value {
    json!({ "op": "put", "id": id, "kind": "link", "fields": { "page": "p", "from": from, "to": to } })
}

/// A page with two linked shapes, by `ann`.
fn plan() -> Board {
    let mut board = Board::new("plan", "Plan", "diagram");
    let ops = json!([
        { "op": "put", "id": "p", "kind": "page", "fields": { "title": "Plan" } },
        shape("a", 0), shape("b", 200), link("l", "a", "b"),
    ]);
    board.apply(&change("ann", 0, ops)).unwrap();
    board
}

fn field(board: &Board, id: &str, name: &str) -> Value {
    board
        .there(id)
        .map_or(Value::Null, |item| item.value(name).clone())
}

fn ids(board: &Board) -> Vec<String> {
    let read = board.read(None);
    let items = read["items"].as_array().unwrap().iter();
    items
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn two_who_set_different_fields_both_succeed_and_the_same_one_is_refused() {
    let mut board = plan();
    let seen = board.revision();
    let set = |by, fields| {
        change(
            by,
            seen,
            json!([{ "op": "set", "id": "a", "fields": fields }]),
        )
    };
    board.apply(&set("bob", json!({ "x": 50 }))).unwrap();
    board
        .apply(&set("cat", json!({ "label": "Cart" })))
        .unwrap();
    let refused = board
        .apply(&set("cat", json!({ "x": 90, "y": 5 })))
        .unwrap_err();
    assert!(refused.why.contains("`x` of `a`"), "{}", refused.why);
    assert_eq!(refused.now[0]["fields"]["x"], 50);
    assert_eq!(field(&board, "a", "y"), 0, "none of it was done");
    // One's own last change was seen.
    board.apply(&set("bob", json!({ "x": 60 }))).unwrap();
    // To say what is there already is no clash.
    assert_eq!(field(&board, "a", "label"), "Cart");
}

#[test]
fn a_change_is_whole_or_not_at_all() {
    let mut board = plan();
    let before = board.read(None);
    let ops = json!([shape("c", 400), { "op": "remove", "id": "a" }, link("m", "c", "a")]);
    let refused = board
        .apply(&change("ann", board.revision(), ops))
        .unwrap_err();
    assert!(refused.why.contains("`to` of `m`"), "{}", refused.why);
    assert_eq!(board.read(None), before);
    assert_eq!((board.count, board.items.len()), (4, 4));
    let sizes: usize = board.sizes.values().sum();
    assert_eq!(board.bytes, sizes);
}

#[test]
fn a_change_sent_twice_is_done_once() {
    let mut board = plan();
    let one = change(
        "ann",
        1,
        json!([{ "op": "set", "id": "a", "fields": { "x": 9 } }]),
    );
    let made = board.apply(&one).unwrap();
    board
        .apply(&change(
            "ann",
            made.revision,
            json!([{ "op": "set", "id": "a", "fields": { "x": 10 } }]),
        ))
        .unwrap();
    assert_eq!(board.apply(&one).unwrap(), made);
    assert_eq!(field(&board, "a", "x"), 10);
}

#[test]
fn what_someone_changed_unseen_is_not_removed() {
    let mut board = plan();
    let seen = board.revision();
    let set = json!([{ "op": "set", "id": "a", "fields": { "label": "Mine" } }]);
    board.apply(&change("bob", seen, set)).unwrap();
    let remove = json!([{ "op": "remove", "id": "a" }]);
    assert!(board.apply(&change("cat", seen, remove.clone())).is_err());
    board
        .apply(&change("cat", board.revision(), remove.clone()))
        .unwrap();
    // Gone already is as good, and what would change it hears so.
    board.apply(&change("bob", seen, remove)).unwrap();
    let set = json!([{ "op": "set", "id": "a", "fields": { "x": 1 } }]);
    let refused = board.apply(&change("ann", seen, set)).unwrap_err();
    assert!(refused.why.contains("`a` was removed"), "{}", refused.why);
}

#[test]
fn links_go_with_a_shape_and_all_of_a_page_with_it() {
    let mut board = plan();
    let remove = |id: &str| json!([{ "op": "remove", "id": id }]);
    board
        .apply(&change("bob", board.revision(), remove("b")))
        .unwrap();
    assert_eq!(ids(&board), ["p", "a"]);
    board.draft_undo("bob", false);
    assert_eq!(ids(&board), ["p", "a", "b", "l"]);
    board
        .apply(&change("bob", board.revision(), remove("p")))
        .unwrap();
    assert_eq!(board.count(), 0);
}

#[test]
fn a_shape_outlives_its_layer() {
    let mut board = plan();
    let ops = json!([
        { "op": "put", "id": "top", "kind": "layer", "fields": { "page": "p", "title": "Top" } },
        { "op": "set", "id": "a", "fields": { "layer": "top" } },
    ]);
    board.apply(&change("ann", 1, ops)).unwrap();
    board
        .apply(&change("bob", 2, json!([{ "op": "remove", "id": "top" }])))
        .unwrap();
    assert!(field(&board, "a", "layer").is_null());
    board
        .apply(&change(
            "ann",
            3,
            json!([{ "op": "set", "id": "a", "fields": { "x": 3 } }]),
        ))
        .unwrap();
}

impl Board {
    fn draft_undo(&mut self, by: &str, again: bool) {
        let id = format!("undo-{}", self.log.next());
        let Drafted::New(draft) = self.undo(by, &id, again).unwrap() else {
            panic!("undone before");
        };
        self.keep(draft);
    }
}

#[test]
fn undo_goes_back_and_forth_over_ones_own_changes_only() {
    let mut board = plan();
    let mut set = |by: &str, x: i64| {
        let ops = json!([{ "op": "set", "id": "a", "fields": { "x": x, "y": x } }]);
        board.apply(&change(by, board.revision(), ops)).unwrap();
    };
    set("bob", 1);
    set("bob", 2);
    board
        .apply(&change(
            "cat",
            3,
            json!([{ "op": "set", "id": "a", "fields": { "y": 7 } }]),
        ))
        .unwrap();
    let at = |board: &Board| (field(board, "a", "x"), field(board, "a", "y"));
    let mut seen = Vec::new();
    for again in [false, false, true, true] {
        board.draft_undo("bob", again);
        seen.push(at(&board));
    }
    // The y that cat set stays.
    let expected = [1, 0, 1, 2].map(|x| (Value::from(x), Value::from(7)));
    assert_eq!(seen, expected);
    assert!(board.undo("bob", "none", true).is_err());

    // Going on ends what could be done again.
    board.draft_undo("bob", false);
    board
        .apply(&change(
            "bob",
            board.revision(),
            json!([{ "op": "set", "id": "b", "fields": { "x": 5 } }]),
        ))
        .unwrap();
    assert!(board.undo("bob", "none", true).is_err());
}

#[test]
fn undoing_a_new_item_leaves_it_to_who_worked_on_it() {
    let mut board = plan();
    board
        .apply(&change("bob", 1, json!([shape("c", 400), shape("d", 600)])))
        .unwrap();
    board
        .apply(&change(
            "cat",
            2,
            json!([{ "op": "set", "id": "c", "fields": { "label": "Kept" } }]),
        ))
        .unwrap();
    board.draft_undo("bob", false);
    assert!(board.there("c").is_some() && board.there("d").is_none());
    // Ann's shapes were linked by nobody else: all of it goes.
    board.draft_undo("ann", false);
    assert!(board.there("a").is_none());
}

#[test]
fn items_stand_where_they_are_put() {
    let mut board = plan();
    let ops = json!([
        { "op": "move", "id": "b", "after": "p" },
        { "op": "move", "id": "l" },
    ]);
    board.apply(&change("ann", 1, ops)).unwrap();
    assert_eq!(ids(&board), ["l", "p", "b", "a"]);
    for number in 0..60 {
        let mut put = shape(&format!("s{number}"), 1);
        put["after"] = "p".into();
        board
            .apply(&change("ann", board.revision(), json!([put])))
            .unwrap();
    }
    assert_eq!(ids(&board)[..4], ["l", "p", "s59", "s58"]);
}

#[test]
fn what_no_window_could_draw_is_refused() {
    let mut board = plan();
    for (field, value) in [
        ("kind", json!("star")),
        ("x", json!("left")),
        ("w", json!(0)),
        ("w", json!(null)),
        ("fill", json!("red")),
        ("label", json!(["a"])),
        ("layer", json!("none")),
        ("page", json!("a")),
        ("colour", json!("#ffffff")),
    ] {
        let ops = json!([{ "op": "set", "id": "a", "fields": { field: value } }]);
        assert!(board.apply(&change("ann", 1, ops)).is_err(), "{field}");
    }
    let ops = json!([{ "op": "put", "id": "no id", "kind": "page", "fields": { "title": "" } }]);
    assert!(board.apply(&change("ann", 1, ops)).is_err());
    assert_eq!(board.revision(), 1);
}

#[test]
fn a_reader_who_saw_too_little_reads_all_of_it() {
    let mut board = plan();
    for round in 0..6 {
        let names: Vec<String> = (0..MOST_OPS).map(|n| format!("s{round}-{n}")).collect();
        let put: Vec<Value> = names.iter().map(|id| shape(id, 0)).collect();
        let remove: Vec<Value> = names
            .iter()
            .map(|id| json!({ "op": "remove", "id": id }))
            .collect();
        for ops in [put, remove] {
            board
                .apply(&change("ann", board.revision(), ops.into()))
                .unwrap();
        }
    }
    let gone = board.items.len() - board.count();
    assert!(gone <= MOST_GONE, "{gone} removed items are kept");
    assert!(board.read(Some(1)).get("since").is_none());
    let last = board.revision() - 1;
    assert_eq!(board.read(Some(last))["since"], last);
    assert!(
        board
            .read(Some(board.revision() + 1))
            .get("since")
            .is_none()
    );
}

#[test]
fn a_page_or_shape_someone_works_on_unseen_is_not_removed() {
    for (id, theirs) in [
        (
            "p",
            json!({ "op": "set", "id": "a", "fields": { "label": "Mine" } }),
        ),
        ("p", shape("c", 400)),
        ("a", link("m", "a", "b")),
    ] {
        let mut board = plan();
        let seen = board.revision();
        board.apply(&change("bob", seen, json!([theirs]))).unwrap();
        let before = board.read(None);
        let remove = json!([{ "op": "remove", "id": id }]);
        let refused = board.apply(&change("cat", seen, remove.clone()));
        assert!(refused.unwrap_err().why.contains("Nothing was done"));
        assert_eq!(board.read(None), before);
        board
            .apply(&change("cat", board.revision(), remove))
            .unwrap();
    }
}

#[test]
fn undoing_a_page_leaves_it_to_who_drew_on_it() {
    let mut board = plan();
    let page = json!({ "op": "put", "id": "q", "kind": "page", "fields": { "title": "Two" } });
    board.apply(&change("bob", 1, json!([page]))).unwrap();
    let mut drawn = shape("c", 0);
    drawn["fields"]["page"] = "q".into();
    board.apply(&change("cat", 2, json!([drawn]))).unwrap();
    // There is nothing else of bob's to take back.
    assert!(board.undo("bob", "none", false).is_err());
    assert_eq!(ids(&board), ["p", "a", "b", "l", "q", "c"]);
    // Nor do the shapes go that someone linked since.
    board
        .apply(&change("cat", 3, json!([link("m", "b", "a")])))
        .unwrap();
    board.draft_undo("ann", false);
    assert_eq!(ids(&board), ["p", "a", "b", "q", "c", "m"]);
}

#[test]
fn what_stands_on_a_moved_item_follows_or_goes() {
    let mut board = plan();
    let ops = json!([
        { "op": "put", "id": "q", "kind": "page", "fields": { "title": "Two" } },
        { "op": "put", "id": "top", "kind": "layer", "fields": { "page": "p", "title": "Top" } },
        { "op": "set", "id": "b", "fields": { "layer": "top" } },
    ]);
    board.apply(&change("ann", 1, ops)).unwrap();
    let moved = |id: &str| json!([{ "op": "set", "id": id, "fields": { "page": "q" } }]);
    // The link was changed by someone who did not see it go.
    let dashed = json!([{ "op": "set", "id": "l", "fields": { "dashed": true } }]);
    board.apply(&change("bob", 2, dashed)).unwrap();
    assert!(board.apply(&change("cat", 2, moved("a"))).is_err());
    board.apply(&change("cat", 3, moved("a"))).unwrap();
    assert!(board.there("l").is_none() && board.there("a").is_some());
    board.apply(&change("cat", 4, moved("top"))).unwrap();
    assert!(field(&board, "b", "layer").is_null());
    // A page that is none any more has nothing on it.
    let kind = json!([{ "op": "put", "id": "p", "kind": "layer", "fields": { "page": "q", "title": "Was" } }]);
    board.apply(&change("cat", 5, kind)).unwrap();
    assert!(board.there("b").is_none());
    for (id, item) in board.all_there() {
        crate::diagram::check(&board, id, item).unwrap();
    }
    // Each can be taken back, and all is as it was.
    for _ in 0..3 {
        board.draft_undo("cat", false);
    }
    assert!(board.there("l").is_some() && field(&board, "b", "layer") == "top");
}

#[test]
fn the_largest_change_can_be_undone_whole() {
    let mut board = plan();
    let before = board.count();
    // As much is gone already as may be kept.
    for round in 0..6 {
        let ids: Vec<String> = (0..MOST_OPS).map(|n| format!("s{round}-{n}")).collect();
        let put: Vec<Value> = ids.iter().map(|id| shape(id, 0)).collect();
        let remove: Vec<Value> = ids
            .iter()
            .map(|id| json!({ "op": "remove", "id": id }))
            .collect();
        for ops in [put, remove] {
            board
                .apply(&change("ann", board.revision(), ops.into()))
                .unwrap();
        }
    }
    assert_eq!(board.count(), before);
    let Ok(Drafted::New(draft)) = board.undo("ann", "back", false) else {
        panic!("nothing to undo");
    };
    board.keep(draft);
    assert_eq!(board.count(), before + MOST_OPS);
    assert_eq!(field(&board, "s5-0", "page"), "p");
}

#[test]
fn a_view_refuses_a_gesture_of_more_than_a_change_takes() {
    let view = include_str!("../../../../app/components/board-data.luau");
    assert!(view.contains(&format!("MOST_OPS = {MOST_OPS}\n")));
    let values = crate::diagram::MOST_VALUES;
    assert!(view.contains(&format!("MOST_VALUES = {values}\n")));
}

/// `count` shapes put on the page `page` of `board`.
fn fill(board: &mut Board, page: &str, count: usize) -> Result<Made, Refused> {
    let mut ops =
        vec![json!({ "op": "put", "id": page, "kind": "page", "fields": { "title": page } })];
    ops.extend((0..count).map(|n| {
        let fields = json!({ "page": page, "kind": "box", "x": n, "y": 0, "w": 90, "h": 40 });
        json!({ "op": "put", "id": format!("{page}-{n}"), "kind": "shape", "fields": fields })
    }));
    let mut made = Err("nothing to do".to_owned().into());
    for (at, ops) in ops.chunks(MOST_OPS).enumerate() {
        let ops = json!(ops);
        let mut change = change("ann", board.revision(), ops);
        change.id = format!("{page}-{at}");
        made = Ok(board.apply(&change)?);
    }
    made
}

#[test]
fn a_page_of_more_than_one_change_takes_comes_back_whole() {
    let mut board = plan();
    let before = board.count();
    for page in ["one", "two", "three", "four"] {
        fill(&mut board, page, 1_100).unwrap();
    }
    let all = board.count();
    // More is gone after the last than is kept for good.
    for page in ["one", "two", "three", "four"] {
        let gone = json!([{ "op": "remove", "id": page }]);
        board.apply(&change("ann", board.revision(), gone)).unwrap();
    }
    fill(&mut board, "five", 1_100).unwrap();
    let gone = json!([{ "op": "remove", "id": "five" }]);
    board.apply(&change("ann", board.revision(), gone)).unwrap();
    assert_eq!(board.count(), before);
    // The oldest was forgotten, as a whole.
    assert!(!board.items.contains_key("one") && !board.items.contains_key("one-7"));
    for back in ["five", "four", "three", "two"] {
        if back == "four" {
            // The changes that drew the fifth.
            board.draft_undo("ann", false);
            board.draft_undo("ann", false);
        }
        board.draft_undo("ann", false);
        let shapes = (0..1_100).all(|n| board.there(&format!("{back}-{n}")).is_some());
        assert!(board.there(back).is_some() && shapes, "{back}");
    }
    assert_eq!(board.count(), all - 1_101);
}

#[test]
fn a_page_holds_no_more_than_a_window_draws() {
    let mut board = plan();
    let refused = fill(&mut board, "q", 1_300).unwrap_err();
    assert!(refused.why.contains("`q` is full"), "{refused:?}");
    assert!(board.there("q-0").is_some() && board.there("q-1000").is_none());
    // Another page has room.
    fill(&mut board, "r", 1_100).unwrap();
}

#[test]
fn a_full_board_makes_room_by_removing() {
    let mut board = plan();
    let before = board.count();
    // Pages of long labels, until no more fit.
    let label = "x".repeat(4_000);
    let page = |page: usize| -> Value {
        let id = format!("full-{page}");
        let mut ops =
            vec![json!({ "op": "put", "id": id, "kind": "page", "fields": { "title": id } })];
        ops.extend((0..400).map(|n| {
            let fields = json!({ "page": id, "kind": "box", "x": n, "y": 0, "w": 9, "h": 9, "label": label });
            json!({ "op": "put", "id": format!("{id}-{n}"), "kind": "shape", "fields": fields })
        }));
        ops.into()
    };
    let mut pages = 0;
    let refused = loop {
        match board.apply(&change("ann", board.revision(), page(pages))) {
            Ok(_) => pages += 1,
            Err(refused) => break refused,
        }
    };
    assert!(refused.why.contains("full"), "{refused:?}");
    // One label fills it to the last byte.
    let left = MOST_BYTES - board.bytes;
    let mut last = 0;
    for n in 0..left / 4_000 {
        let fields =
            json!({ "page": "p", "kind": "box", "x": n, "y": 0, "w": 9, "h": 9, "label": label });
        let ops =
            json!([{ "op": "put", "id": format!("fill-{n}"), "kind": "shape", "fields": fields }]);
        if board.apply(&change("ann", board.revision(), ops)).is_err() {
            break;
        }
        last = n + 1;
    }
    assert!(last > 0 || left < 8_000);
    let all = board.count();
    let gone = json!([{ "op": "remove", "id": "full-0" }]);
    board.apply(&change("ann", board.revision(), gone)).unwrap();
    assert_eq!(board.count(), all - 401);
    // What went can come back, and what took its place is counted.
    board.draft_undo("ann", false);
    assert_eq!(board.count(), all);
    for n in 0..pages {
        let gone = json!([{ "op": "remove", "id": format!("full-{n}") }]);
        board.apply(&change("ann", board.revision(), gone)).unwrap();
    }
    assert_eq!(board.count(), before + last);
    // There is room again, and what is kept for undo has an end too.
    board
        .apply(&change("ann", board.revision(), page(0)))
        .unwrap();
    assert!(board.bytes <= MOST_BYTES);
}
