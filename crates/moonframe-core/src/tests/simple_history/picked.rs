//! Several chats ticked in Earlier Chats, and deleted together.
use super::*;

/// A click on the row of `id`, with `held` down.
fn click(ws: &mut Workspace, id: &str, held: Option<&'static str>) {
    let mut msg = std::collections::BTreeMap::from([("open".to_owned(), id.into())]);
    msg.extend(held.map(|key| (key.to_owned(), true.into())));
    tell(ws, Data::Map(msg));
}

/// The chats the provider was asked to delete, and each message.
fn closed(ws: &mut Workspace) -> (Vec<String>, Vec<Data>) {
    let out: Vec<Data> = sent(ws)
        .into_iter()
        .filter(|msg| msg.get("close").is_some())
        .collect();
    let ids = out.iter().map(|msg| match msg.get("close") {
        Some(Data::String(id)) => id.to_string(),
        other => panic!("{other:?}"),
    });
    (ids.collect(), out)
}

fn rows(from: usize, count: usize) -> Data {
    let rows = (from..from + count).map(|n| row(&format!("c{n}"), 3, "Today"));
    Data::List(rows.collect())
}

/// Answers the page asked for with a hundred chats, `more` to come after.
fn next_page(ws: &mut Workspace, from: usize, more: bool) {
    let next = asked(ws, "history");
    let mut fields = vec![("rows", rows(from, 100))];
    fields.extend(more.then(|| ("next", "n".into())));
    answer(ws, &next, &fields);
}

#[test]
fn ticked_chats_are_deleted_together_once_the_user_agrees() {
    let (_user, mut ws) = opened();
    tell(&mut ws, "picking");
    assert!(says(&ws, LIST, "Select chats"));
    tell(&mut ws, "delete-picked");
    assert!(!says(&ws, LIST, "Cancel"), "nothing is ticked");
    click(&mut ws, "a", None);
    click(&mut ws, "b", None);
    assert!(sent(&mut ws).is_empty(), "a click ticks, and opens none");
    assert!(says(&ws, LIST, "2 selected"));
    click(&mut ws, "b", None);
    assert!(says(&ws, LIST, "1 selected"));
    tell(&mut ws, "delete-picked");
    assert!(says(&ws, LIST, "Delete “Title of a”?"));
    tell(&mut ws, "keep");
    tell(&mut ws, "delete");
    assert!(closed(&mut ws).0.is_empty(), "it was kept");
    click(&mut ws, "b", None);
    tell(&mut ws, "delete-picked");
    assert!(says(&ws, LIST, "Delete 2 chats?"));
    tell(&mut ws, "delete");
    assert_eq!(closed(&mut ws).0, ["a", "b"]);
    // They leave the list at once, and their day with them.
    assert!(listed(&ws).is_empty(), "{:?}", listed(&ws));
    assert!(!says(&ws, LIST, "2 selected"));
}

#[test]
fn keys_held_begin_a_selection_and_escape_ends_it() {
    let (_user, mut ws) = opened();
    let page = map([("msg", "more".into())]);
    tell(&mut ws, page);
    let next = asked(&mut ws, "history");
    answer(&mut ws, &next, &[("rows", rows(0, 4))]);
    click(&mut ws, "b", Some("secondary"));
    assert!(says(&ws, LIST, "1 selected"));
    click(&mut ws, "c2", Some("shift"));
    assert!(says(&ws, LIST, "4 selected"));
    // A copy is not one of the user's own.
    assert!(!says(&ws, LIST, "From a friend"));
    tell(&mut ws, map([("msg", "escape".into())]));
    assert!(ws.slot(LIST).is_some(), "the list stays open");
    assert!(!says(&ws, LIST, "4 selected"));
    click(&mut ws, "b", None);
    assert_eq!(
        asked(&mut ws, "open_past").get("open_past"),
        Some(&"b".into())
    );
}

#[test]
fn ticks_stay_through_a_search_and_the_question_names_them() {
    let (_user, mut ws) = opened();
    click(&mut ws, "a", Some("secondary"));
    typed(&mut ws, "other");
    let search = asked(&mut ws, "search");
    // The list still shows what was there before the search.
    tell(&mut ws, "pick-all");
    assert!(says(&ws, LIST, "1 selected"));
    answer(&mut ws, &search, &[
        ("hits", rows(0, 2)),
        ("seq", search.get("seq").unwrap().clone()),
        ("more", true.into()),
    ]);
    assert!(says(&ws, LIST, "All Listed"));
    tell(&mut ws, "pick-all");
    assert!(says(&ws, LIST, "3 selected"));
    tell(&mut ws, "delete-picked");
    assert!(says(&ws, LIST, "Title of a"), "though it does not show");
    tell(&mut ws, "delete");
    assert_eq!(closed(&mut ws).0, ["a", "c0", "c1"]);
}

#[test]
fn all_of_a_long_history_goes_a_few_at_a_time() {
    let (_user, mut ws) = opened();
    tell(&mut ws, "picking");
    tell(&mut ws, "pick-all");
    // The rest of the pages are read first.
    for (from, more) in [(0, true), (100, true), (200, false)] {
        next_page(&mut ws, from, more);
    }
    assert!(says(&ws, LIST, "302 selected"));
    tell(&mut ws, "delete-picked");
    assert!(says(&ws, LIST, "and 297 more"));
    tell(&mut ws, "delete");
    // What others sent is not the user's to clear out here.
    assert_eq!(listed(&ws), ["Received", "From a friend"]);
    let mut gone = Vec::new();
    loop {
        let (ids, asks) = closed(&mut ws);
        if ids.is_empty() {
            break;
        }
        assert!(ids.len() <= 10);
        gone.extend(ids);
        for ask in asks {
            answer(&mut ws, &ask, &[]);
        }
    }
    assert_eq!(gone.len(), 302);
    gone.sort();
    gone.dedup();
    assert_eq!(gone.len(), 302, "each once");
}

#[test]
fn a_page_read_meanwhile_leaves_them_out_unless_one_was_refused() {
    let (_user, mut ws) = opened();
    click(&mut ws, "a", Some("secondary"));
    tell(&mut ws, "delete-picked");
    tell(&mut ws, "delete");
    let close = closed(&mut ws).1.remove(0);
    ws.set_host("chat", service(2, 3, 0, 0));
    let page = asked(&mut ws, "history");
    let both = || Data::List(vec![row("a", 1, "Today"), row("b", 2, "Today")]);
    answer(&mut ws, &page, &[("rows", both()), ("next", "n".into())]);
    assert_eq!(listed(&ws), ["Today", "Title of b"]);
    answer(&mut ws, &close, &[
        ("ok", false.into()),
        ("error", "The disk is full.".into()),
    ]);
    assert!(says(&ws, LIST, "The disk is full."));
    let page = asked(&mut ws, "history");
    answer(&mut ws, &page, &[("rows", both()), ("next", "n".into())]);
    assert_eq!(listed(&ws), ["Today", "Title of a", "Title of b"]);
}

/// As many as the list ever holds: one message may not carry a table for each.
#[test]
fn as_many_as_the_list_holds_can_be_deleted() {
    let (_user, mut ws) = opened();
    tell(&mut ws, "picking");
    tell(&mut ws, "pick-all");
    for from in (0..5000).step_by(100) {
        next_page(&mut ws, from, true);
    }
    assert!(says(&ws, LIST, "5002 selected"));
    tell(&mut ws, "delete-picked");
    tell(&mut ws, "delete");
    let (ids, asks) = closed(&mut ws);
    assert_eq!(ids[..3], ["a", "b", "c0"]);
    for ask in asks {
        answer(&mut ws, &ask, &[]);
    }
    assert_eq!(closed(&mut ws).0.len(), 10, "and on");
}

#[test]
fn one_refused_during_a_search_is_looked_for_again() {
    let (_user, mut ws) = opened();
    typed(&mut ws, "title");
    let search = asked(&mut ws, "search");
    let found = |of: &Data| {
        [
            ("hits", rows(0, 2)),
            ("seq", of.get("seq").unwrap().clone()),
            ("more", false.into()),
        ]
    };
    answer(&mut ws, &search, &found(&search));
    click(&mut ws, "c0", Some("secondary"));
    tell(&mut ws, "delete-picked");
    tell(&mut ws, "delete");
    assert_eq!(listed(&ws), ["Title of c1"]);
    let close = closed(&mut ws).1.remove(0);
    answer(&mut ws, &close, &[
        ("ok", false.into()),
        ("error", "The disk is full.".into()),
    ]);
    let again = asked(&mut ws, "search");
    answer(&mut ws, &again, &found(&again));
    assert_eq!(listed(&ws), ["Title of c0", "Title of c1"]);
}

#[test]
fn one_that_began_to_work_since_it_was_ticked_is_said_to() {
    let (_user, mut ws) = opened();
    click(&mut ws, "a", Some("secondary"));
    ws.set_host("chat", service(2, 3, 0, 0));
    let page = asked(&mut ws, "history");
    let Data::Map(mut works) = row("a", 1, "Today") else {
        panic!("a row");
    };
    works.insert("working".to_owned(), true.into());
    answer(&mut ws, &page, &[(
        "rows",
        Data::List(vec![Data::Map(works)]),
    )]);
    tell(&mut ws, "delete-picked");
    assert!(
        words(&ws, LIST)
            .iter()
            .any(|word| word.ends_with("It is still working, and will be stopped."))
    );
}
