//! Settings' page about chats (`examples/simple/mods/settings-chats`): how
//! long they are kept, and whether the examples show.
use super::*;

pub(super) const PAGE: &str = "settings-chats/chat-settings#page";

#[test]
fn a_limit_says_what_it_would_delete_and_waits_for_the_user() {
    let (_user, mut ws) = simple();
    ws.set_host("chat", service(1, 40, 0, 0));
    fine(&ws);
    assert!(says(&ws, PAGE, "Delete old chats"));
    let send = |ws: &mut Workspace, msg: Data| {
        sent(ws);
        ws.send(PAGE, PAGE, msg);
        fine(ws);
    };
    send(&mut ws, map([("limit", "30".into())]));
    let first = asked(&mut ws, "keep_chats");
    assert_eq!(first.get("confirm"), None);
    send(&mut ws, map([("limit", "90".into())]));
    let second = asked(&mut ws, "keep_chats");
    let days = second.get("keep_chats").and_then(|keep| keep.get("days"));
    assert_eq!(days, Some(&Data::Integer(90)));
    assert_eq!(second.get("confirm"), None);
    // Nothing to confirm before the count for this limit is there.
    send(&mut ws, "confirm".into());
    answer_to(&mut ws, PAGE, &first, &[(
        "would_delete",
        Data::Integer(30),
    )]);
    assert!(!says(&ws, PAGE, "Delete 30 Chats"));
    assert!(sent(&mut ws).is_empty());
    answer_to(&mut ws, PAGE, &second, &[(
        "would_delete",
        Data::Integer(12),
    )]);
    assert!(says(
        &ws,
        PAGE,
        "12 chats are older than 90 days and would be deleted now."
    ));
    send(&mut ws, "cancel".into());
    assert!(sent(&mut ws).is_empty());
    assert!(!says(&ws, PAGE, "Delete 12 Chats"));
    // Once more, and confirmed.
    send(&mut ws, map([("limit", "90".into())]));
    let tried = asked(&mut ws, "keep_chats");
    answer_to(&mut ws, PAGE, &tried, &[(
        "would_delete",
        Data::Integer(12),
    )]);
    send(&mut ws, "confirm".into());
    let set = asked(&mut ws, "keep_chats");
    assert_eq!(set.get("confirm"), Some(&true.into()));
    // Without a limit nothing can go, so nothing is asked.
    send(
        &mut ws,
        map([("keep", "favorites".into()), ("on", false.into())]),
    );
    assert_eq!(
        asked(&mut ws, "keep_chats").get("confirm"),
        Some(&true.into())
    );
    send(&mut ws, map([("examples", false.into())]));
    assert_eq!(
        asked(&mut ws, "hide_examples").get("hide_examples"),
        Some(&true.into())
    );
}

#[test]
fn with_a_limit_letting_favorites_go_waits_too() {
    let (_user, mut ws) = simple();
    let Data::Map(mut shared) = service(1, 40, 0, 0) else {
        panic!("a map");
    };
    let Some(Data::Map(history)) = shared.get_mut("history") else {
        panic!("a map");
    };
    let keep = map([
        ("days", Data::Integer(90)),
        ("favorites", true.into()),
        ("filed", false.into()),
    ]);
    history.insert("keep".into(), keep);
    ws.set_host("chat", Data::Map(shared));
    let confirms = |ws: &mut Workspace, msg: Data| {
        sent(ws);
        ws.send(PAGE, PAGE, msg);
        asked(ws, "keep_chats").get("confirm").is_some()
    };
    let keep = |what: &str, on: bool| map([("keep", what.into()), ("on", on.into())]);
    assert!(!confirms(&mut ws, keep("favorites", false)));
    // Still about the favorites, so a longer limit waits with it.
    assert!(!confirms(&mut ws, map([("limit", "365".into())])));
    // On its own it only keeps more.
    assert!(!confirms(&mut ws, keep("filed", true)));
    ws.send(PAGE, PAGE, "cancel".into());
    ws.send(PAGE, PAGE, map([("limit", "365".into())]));
    assert!(asked(&mut ws, "keep_chats").get("confirm").is_some());
}

#[test]
fn earlier_chats_leads_to_the_page() {
    let (_user, mut ws) = opened();
    ws.take_requests();
    tell(&mut ws, "settings");
    let asked = format!("{:?}", ws.take_requests());
    assert!(asked.contains("settings-chats"), "{asked}");
    assert!(ws.shipped_module("settings-chats"));
}

#[test]
fn a_limit_left_waiting_is_counted_again_as_the_page_shows() {
    let (_user, mut ws) = simple();
    ws.set_host("chat", service(1, 40, 0, 0));
    let shows = map([
        ("topic", "app/window".into()),
        ("value", map([("active", true.into())])),
    ]);
    sent(&mut ws);
    ws.send("topic:app/window", "settings-chats", shows.clone());
    assert!(sent(&mut ws).is_empty());
    ws.send(PAGE, PAGE, map([("limit", "30".into())]));
    let first = asked(&mut ws, "keep_chats");
    answer_to(&mut ws, PAGE, &first, &[("would_delete", Data::Integer(2))]);
    assert!(says(&ws, PAGE, "Delete 2 Chats"));
    ws.send("topic:app/window", "settings-chats", shows);
    let second = asked(&mut ws, "keep_chats");
    assert_eq!(second.get("confirm"), None);
    // The old count is no longer there to confirm.
    assert!(!says(&ws, PAGE, "Delete 2 Chats"));
    ws.send(PAGE, PAGE, "confirm".into());
    assert!(sent(&mut ws).is_empty());
    answer_to(&mut ws, PAGE, &first, &[("would_delete", Data::Integer(3))]);
    assert!(!says(&ws, PAGE, "Delete 3 Chats"));
    answer_to(&mut ws, PAGE, &second, &[(
        "would_delete",
        Data::Integer(4),
    )]);
    assert!(says(&ws, PAGE, "Delete 4 Chats"));
}
