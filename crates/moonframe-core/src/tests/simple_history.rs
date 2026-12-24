//! Earlier Chats in Simple (`examples/simple`), against what the chat
//! provider answers (plans/simple-history.md): pages by date, search,
//! folders, what is unread, and how long chats are kept.
use {
    super::*,
    crate::{AppLayer, Request, Room, Roots, SHELL, WindowState},
};

const LIST: &str = "shell/chat-history#list";
const SETTINGS: &str = "shell/chat-settings#settings";

fn map<const N: usize>(fields: [(&'static str, Data); N]) -> Data {
    Data::map(fields)
}

fn simple() -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "mods/window-2/main.luau",
        r#"return mod { tab = { title = "Map", icon = "map", props = {} }, view = function() return ui.text "map" end }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("examples/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(app),
        None,
        user.path().to_owned(),
    );
    let mut ws = Workspace::open(roots, false);
    ws.take_outbox();
    ws.take_requests();
    (user, ws)
}

/// What the provider shares: `total` chats, `unread` of them, and how many
/// examples are unread.
fn service(revision: i64, total: i64, unread: i64, examples: i64) -> Data {
    let folder = |id: &str, name: &str| {
        map([
            ("id", id.into()),
            ("name", name.into()),
            ("count", Data::Integer(1)),
            ("unread", Data::Integer(0)),
        ])
    };
    let example = map([
        ("id", "trip".into()),
        ("title", "Plan a weekend".into()),
        ("kind", "Map".into()),
        ("icon", "map".into()),
        ("reply", "Three stops.".into()),
        ("unread", (examples > 0).into()),
        (
            "picture",
            map([
                ("width", Data::Integer(206)),
                ("height", Data::Integer(104)),
                ("marks", "0,0,206,104,accent/20".into()),
            ]),
        ),
        (
            "next",
            map([
                ("label", "Plan mine".into()),
                ("prompt", "Plan my trip.".into()),
            ]),
        ),
    ]);
    map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("cwd", "/mods".into()),
        ("chats", Data::List(vec![])),
        (
            "history",
            map([
                ("revision", Data::Integer(revision)),
                ("total", Data::Integer(total)),
                ("unread", Data::Integer(unread)),
                (
                    "folders",
                    Data::List(vec![folder("f1", "Home"), folder("f2", "Work")]),
                ),
                (
                    "keep",
                    map([
                        ("days", Data::Integer(0)),
                        ("favorites", true.into()),
                        ("filed", true.into()),
                    ]),
                ),
            ]),
        ),
        (
            "examples",
            map([
                ("hidden", false.into()),
                ("unread", Data::Integer(examples)),
                ("list", Data::List(vec![example])),
            ]),
        ),
        (
            "copies",
            Data::List(vec![map([
                ("id", "copy1".into()),
                ("title", "From a friend".into()),
                ("from", "Ana".into()),
            ])]),
        ),
    ])
}

fn row(id: &str, window: i64, day: &str) -> Data {
    map([
        ("chat", id.into()),
        ("cwd", format!("/mods/window-{window}").as_str().into()),
        ("title", format!("Title of {id}").as_str().into()),
        ("reply", format!("Reply of {id}").as_str().into()),
        ("favorite", false.into()),
        ("unread", (id == "a").into()),
        ("working", false.into()),
        ("updated", Data::Integer(1)),
        ("day", day.into()),
        ("time", "14:20".into()),
    ])
}

/// What was sent to the provider since last asked.
fn sent(ws: &mut Workspace) -> Vec<Data> {
    let out = ws.take_outbox().into_iter();
    out.filter(|(to, ..)| to == "chat")
        .map(|(_, from, msg)| {
            // Only the shell may drive it, and what it draws.
            assert!(from == SHELL || from.starts_with("shell/"), "{from}");
            msg
        })
        .collect()
}

/// The one with `key` among what was sent.
fn asked(ws: &mut Workspace, key: &str) -> Data {
    let out = sent(ws);
    let found = out.iter().rev().find(|msg| msg.get(key).is_some());
    found
        .unwrap_or_else(|| panic!("no {key} in {out:?}"))
        .clone()
}

fn answer(ws: &mut Workspace, to: &Data, fields: &[(&'static str, Data)]) {
    let mut answer = std::collections::BTreeMap::from([
        ("reply".to_owned(), to.get("id").unwrap().clone()),
        ("ok".to_owned(), true.into()),
    ]);
    answer.extend(
        fields
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone())),
    );
    ws.send("provider:chat", SHELL, Data::Map(answer));
    fine(ws);
}

#[track_caller]
fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[track_caller]
fn tell(ws: &mut Workspace, msg: impl Into<Data>) {
    ws.send(LIST, LIST, msg.into());
    fine(ws);
}

/// Types in the search field.
fn typed(ws: &mut Workspace, text: &str) {
    tell(ws, map([("msg", "query".into()), ("value", text.into())]));
}

/// The words the module `name` draws, in order; not what is closed.
fn words(ws: &Workspace, name: &str) -> Vec<String> {
    fn walk(node: &Node, out: &mut Vec<String>) {
        match node {
            Node::Text(text) => out.push(text.text.to_string()),
            Node::Button(button) => out.push(button.label.clone()),
            Node::Stack(stack) => stack.children.iter().for_each(|child| walk(child, out)),
            Node::List(list) => list.rows.iter().for_each(|row| walk(row, out)),
            Node::Split(split) => split
                .panes
                .iter()
                .flat_map(|pane| &pane.children)
                .for_each(|child| walk(child, out)),
            Node::Popover(popover) => {
                popover.anchor.iter().for_each(|child| walk(child, out));
                if popover.open {
                    walk(&popover.content, out);
                }
            },
            Node::Overlay(overlay) if overlay.open => walk(&overlay.content, out),
            _ => {},
        }
    }
    let mut out = Vec::new();
    if let Some(view) = ws.slot(name).and_then(|slot| slot.view()) {
        walk(view, &mut out);
    }
    out
}

/// The chats and headings the list shows.
fn listed(ws: &Workspace) -> Vec<String> {
    let starts = [
        "Title of ",
        "Today",
        "Yesterday",
        "November",
        "Received",
        "From a",
    ];
    let mut words = words(ws, LIST);
    // The rail says Received too, before the list.
    if let Some(at) = words.iter().position(|word| word == "Examples") {
        words.drain(..at);
    }
    words.retain(|word| starts.iter().any(|start| word.starts_with(start)));
    words
}

fn says(ws: &Workspace, name: &str, word: &str) -> bool {
    words(ws, name).iter().any(|said| said == word)
}

/// Earlier Chats, open on two pages' worth of chats, the first there.
fn opened() -> (tempfile::TempDir, Workspace) {
    let (user, mut ws) = simple();
    ws.set_host("chat", service(1, 3, 1, 0));
    ws.take_outbox();
    ws.send(SHELL, SHELL, "history".into());
    let page = asked(&mut ws, "history");
    assert_eq!(page.get("history"), Some(&"recent".into()));
    answer(&mut ws, &page, &[
        (
            "rows",
            Data::List(vec![row("a", 1, "Today"), row("b", 2, "Today")]),
        ),
        ("next", "n1".into()),
    ]);
    ws.take_requests();
    (user, ws)
}

#[test]
fn chats_show_by_day_and_the_next_page_comes_as_the_end_nears() {
    let (_user, mut ws) = opened();
    assert_eq!(listed(&ws), ["Today", "Title of a", "Title of b"]);
    tell(&mut ws, "more");
    let page = asked(&mut ws, "history");
    assert_eq!(page.get("after"), Some(&"n1".into()));
    // Asked again while it is on its way, no second request goes.
    tell(&mut ws, "more");
    assert!(sent(&mut ws).is_empty());
    answer(&mut ws, &page, &[(
        "rows",
        Data::List(vec![row("c", 3, "Yesterday")]),
    )]);
    // The end of the chats, and then what others sent.
    assert_eq!(listed(&ws), [
        "Today",
        "Title of a",
        "Title of b",
        "Yesterday",
        "Title of c",
        "Received",
        "From a friend"
    ]);
    tell(&mut ws, "more");
    assert!(sent(&mut ws).is_empty());
}

#[test]
fn a_new_revision_is_read_as_far_as_before_and_replaces_all_at_once() {
    let (_user, mut ws) = opened();
    tell(&mut ws, "more");
    let page = asked(&mut ws, "history");
    answer(&mut ws, &page, &[(
        "rows",
        Data::List(vec![row("c", 3, "Yesterday")]),
    )]);
    let before = listed(&ws);
    ws.set_host("chat", service(2, 3, 0, 0));
    let first = asked(&mut ws, "history");
    assert_eq!(first.get("after"), None);
    assert_eq!(listed(&ws), before, "what was there stays meanwhile");
    // Fewer than were asked for: the rest is asked for before any shows.
    answer(&mut ws, &first, &[
        ("rows", Data::List(vec![row("c", 3, "Today")])),
        ("next", "n2".into()),
    ]);
    assert_eq!(listed(&ws), before);
    let second = asked(&mut ws, "history");
    assert_eq!(second.get("after"), Some(&"n2".into()));
    // Changed once more on the way: read again after, not dropped.
    ws.set_host("chat", service(3, 3, 0, 0));
    assert!(sent(&mut ws).is_empty());
    answer(&mut ws, &second, &[(
        "rows",
        Data::List(vec![
            row("c", 3, "Today"),
            row("a", 1, "Today"),
            row("b", 2, "Yesterday"),
        ]),
    )]);
    assert_eq!(listed(&ws)[..5], [
        "Today",
        "Title of c",
        "Title of a",
        "Yesterday",
        "Title of b"
    ]);
    assert_eq!(asked(&mut ws, "history").get("after"), None);
}

#[test]
fn a_search_keeps_what_shows_until_its_own_answer_comes() {
    let (_user, mut ws) = opened();
    typed(&mut ws, "in");
    let old = asked(&mut ws, "search");
    typed(&mut ws, "insul");
    let new = asked(&mut ws, "search");
    assert_ne!(old.get("seq"), new.get("seq"));
    let hit = |id: &str| {
        let Data::Map(mut hit) = row(id, 2, "Today") else {
            panic!("a row");
        };
        hit.extend([
            ("before".to_owned(), "if your roof ".into()),
            ("found".to_owned(), "insulation".into()),
            ("after".to_owned(), " is done".into()),
        ]);
        Data::Map(hit)
    };
    let hits = |of: &Data, ids: &[&str]| {
        [
            ("hits", Data::List(ids.iter().map(|id| hit(id)).collect())),
            ("seq", of.get("seq").unwrap().clone()),
            ("more", false.into()),
        ]
    };
    answer(&mut ws, &old, &hits(&old, &["z"]));
    assert_eq!(listed(&ws), ["Today", "Title of a", "Title of b"]);
    answer(&mut ws, &new, &hits(&new, &["x", "y"]));
    assert_eq!(listed(&ws), ["Title of x", "Title of y"]);
    assert!(says(&ws, LIST, "2 chats, newest first"));
    assert!(says(&ws, LIST, "if your roof insulation is done"));
    // Typed on, the last results stay until the next.
    typed(&mut ws, "insula");
    assert_eq!(listed(&ws), ["Title of x", "Title of y"]);
    let newest = asked(&mut ws, "search");
    // Return before the answer waits for it, and opens its first.
    tell(&mut ws, map([("msg", "choose".into())]));
    assert!(sent(&mut ws).is_empty());
    answer(&mut ws, &newest, &hits(&newest, &["y", "x"]));
    assert_eq!(
        asked(&mut ws, "open_past").get("open_past"),
        Some(&"y".into())
    );
}

#[test]
fn the_arrows_choose_and_escape_clears_then_closes() {
    let (_user, mut ws) = opened();
    // Past the day's heading, onto the chats.
    tell(&mut ws, map([("msg", "down".into())]));
    tell(&mut ws, map([("msg", "down".into())]));
    tell(&mut ws, map([("msg", "up".into())]));
    typed(&mut ws, "x");
    sent(&mut ws);
    tell(&mut ws, map([("msg", "escape".into())]));
    assert!(ws.slot(LIST).is_some());
    assert_eq!(listed(&ws), ["Today", "Title of a", "Title of b"]);
    tell(&mut ws, map([("msg", "down".into())]));
    tell(&mut ws, map([("msg", "down".into())]));
    tell(&mut ws, map([("msg", "choose".into())]));
    let open = asked(&mut ws, "open_past");
    assert_eq!(open.get("open_past"), Some(&"b".into()));
    assert_eq!(open.get("wake"), Some(&true.into()));
    ws.send(SHELL, SHELL, "history".into());
    ws.send(LIST, LIST, map([("msg", "escape".into())]));
    assert!(ws.slot(LIST).is_none(), "nothing to clear: it closes");
}

#[test]
fn a_row_is_marked_filed_and_deleted_from_its_menu() {
    let (_user, mut ws) = opened();
    let menu = |ws: &mut Workspace, id: &str, pick: &str| {
        tell(ws, map([("menu", id.into())]));
        assert!(says(ws, LIST, "Delete…"));
        tell(ws, map([("pick", pick.into())]));
        assert!(!says(ws, LIST, "Delete…"));
    };
    menu(&mut ws, "a", "read");
    let read = asked(&mut ws, "read");
    assert_eq!(
        (read.get("read"), read.get("on")),
        (Some(&"a".into()), Some(&true.into()))
    );
    // It shows at once, so the same item now marks it unread.
    menu(&mut ws, "a", "read");
    assert_eq!(asked(&mut ws, "read").get("on"), Some(&false.into()));
    menu(&mut ws, "b", "favorite");
    let mark = asked(&mut ws, "favorite");
    assert_eq!(
        (mark.get("favorite"), mark.get("on")),
        (Some(&"b".into()), Some(&true.into()))
    );
    menu(&mut ws, "b", "to:f2");
    let moved = asked(&mut ws, "move");
    assert_eq!(
        (moved.get("move"), moved.get("folder")),
        (Some(&"b".into()), Some(&"f2".into()))
    );
    menu(&mut ws, "b", "no-folder");
    assert_eq!(asked(&mut ws, "move").get("folder"), Some(&false.into()));

    // A new folder is made, then the chat goes in it.
    menu(&mut ws, "b", "new-folder");
    tell(
        &mut ws,
        map([("msg", "naming".into()), ("value", " Travel ".into())]),
    );
    tell(
        &mut ws,
        map([("msg", "named".into()), ("value", " Travel ".into())]),
    );
    let made = asked(&mut ws, "new_folder");
    assert_eq!(made.get("new_folder"), Some(&"Travel".into()));
    // The field going away makes no second one.
    tell(
        &mut ws,
        map([("msg", "named".into()), ("value", "Travel".into())]),
    );
    assert!(sent(&mut ws).is_empty());
    answer(&mut ws, &made, &[("folder", "f3".into())]);
    assert_eq!(asked(&mut ws, "move").get("folder"), Some(&"f3".into()));

    // Deleting asks first.
    menu(&mut ws, "a", "delete");
    assert!(says(&ws, LIST, "Delete “Title of a”?"));
    assert!(sent(&mut ws).is_empty());
    tell(&mut ws, "keep");
    tell(&mut ws, "delete");
    assert!(sent(&mut ws).is_empty(), "it was kept");
    menu(&mut ws, "a", "delete");
    tell(&mut ws, "delete");
    assert_eq!(asked(&mut ws, "close").get("close"), Some(&"a".into()));
}

#[test]
fn a_change_the_provider_refuses_is_taken_back_and_said() {
    let (_user, mut ws) = opened();
    tell(&mut ws, map([("menu", "b".into())]));
    tell(&mut ws, map([("pick", "to:f1".into())]));
    let moved = asked(&mut ws, "move");
    answer(&mut ws, &moved, &[
        ("ok", false.into()),
        ("error", "disk full".into()),
    ]);
    assert!(says(&ws, LIST, "disk full"));
    assert_eq!(asked(&mut ws, "history").get("after"), None);
}

#[test]
fn a_chat_dragged_onto_a_folder_moves_there() {
    let (_user, mut ws) = opened();
    let onto = |place: &str, phase: &str| {
        map([
            ("onto", place.into()),
            ("phase", phase.into()),
            ("carry", map([("chat", "b".into())])),
        ])
    };
    tell(&mut ws, onto("f1", "over"));
    assert!(sent(&mut ws).is_empty());
    tell(&mut ws, onto("f1", "drop"));
    let moved = asked(&mut ws, "move");
    assert_eq!(
        (moved.get("move"), moved.get("folder")),
        (Some(&"b".into()), Some(&"f1".into()))
    );
    tell(&mut ws, onto("favorites", "drop"));
    assert_eq!(
        asked(&mut ws, "favorite").get("favorite"),
        Some(&"b".into())
    );
}

#[test]
fn folders_narrow_the_list_and_are_renamed_and_deleted() {
    let (_user, mut ws) = opened();
    assert!(says(&ws, LIST, "Folders"));
    tell(&mut ws, map([("go", "f1".into())]));
    let page = asked(&mut ws, "history");
    assert_eq!(page.get("history"), Some(&"f1".into()));
    answer(&mut ws, &page, &[(
        "rows",
        Data::List(vec![row("b", 2, "Today")]),
    )]);
    assert_eq!(listed(&ws), ["Today", "Title of b"]);
    tell(&mut ws, map([("folder_menu", "f1".into())]));
    tell(&mut ws, map([("pick", "rename-folder".into())]));
    tell(
        &mut ws,
        map([("msg", "naming".into()), ("value", "House".into())]),
    );
    tell(&mut ws, map([("msg", "named".into())]));
    let renamed = asked(&mut ws, "rename_folder");
    assert_eq!(renamed.get("name"), Some(&"House".into()));
    tell(&mut ws, map([("folder_menu", "f1".into())]));
    tell(&mut ws, map([("pick", "delete-folder".into())]));
    assert!(sent(&mut ws).is_empty(), "it asks first");
    tell(&mut ws, "delete");
    let out = sent(&mut ws);
    assert!(
        out.iter()
            .any(|msg| msg.get("delete_folder") == Some(&"f1".into())),
        "{out:?}"
    );
    // The folder shown is gone, so Recent shows.
    assert!(
        out.iter()
            .any(|msg| msg.get("history") == Some(&"recent".into())),
        "{out:?}"
    );
}

#[test]
fn without_a_folder_no_heading_shows_but_a_way_to_make_one() {
    let (_user, mut ws) = simple();
    let Data::Map(mut shared) = service(1, 1, 0, 0) else {
        panic!("a map");
    };
    let Some(Data::Map(history)) = shared.get_mut("history") else {
        panic!("a map");
    };
    history.insert("folders".into(), Data::List(vec![]));
    ws.set_host("chat", Data::Map(shared));
    ws.send(SHELL, SHELL, "history".into());
    assert!(says(&ws, LIST, "Recent"));
    assert!(!says(&ws, LIST, "Folders"));
    assert!(says(&ws, LIST, "New folder"));
    tell(&mut ws, "new-folder");
    // The field to name it is there instead.
    assert!(says(&ws, LIST, "Folders"));
    assert!(!says(&ws, LIST, "New folder"));
}

#[test]
fn the_places_fold_away_in_a_narrow_window() {
    let (_user, mut ws) = opened();
    let size = |width| WindowState {
        size: Some((width, 560)),
        ..WindowState::default()
    };
    ws.set_window(size(860));
    assert!(says(&ws, LIST, "Favorites"));
    ws.set_window(size(560));
    assert!(!says(&ws, LIST, "Favorites"));
    tell(&mut ws, "rail");
    assert!(says(&ws, LIST, "Favorites"));
    tell(&mut ws, map([("go", "favorites".into())]));
    assert!(!says(&ws, LIST, "Favorites"));
}

#[test]
fn a_limit_says_what_it_would_delete_and_waits_for_the_user() {
    let (_user, mut ws) = simple();
    ws.set_host("chat", service(1, 40, 0, 0));
    ws.send(SHELL, SHELL, "settings".into());
    fine(&ws);
    assert!(says(&ws, SETTINGS, "Delete old chats"));
    let send = |ws: &mut Workspace, msg: Data| {
        sent(ws);
        ws.send(SETTINGS, SETTINGS, msg);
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
    answer(&mut ws, &first, &[("would_delete", Data::Integer(30))]);
    assert!(!says(&ws, SETTINGS, "Delete 30 Chats"));
    assert!(sent(&mut ws).is_empty());
    answer(&mut ws, &second, &[("would_delete", Data::Integer(12))]);
    assert!(says(
        &ws,
        SETTINGS,
        "12 chats are older than 90 days and would be deleted now."
    ));
    send(&mut ws, "cancel".into());
    assert!(sent(&mut ws).is_empty());
    assert!(!says(&ws, SETTINGS, "Delete 12 Chats"));
    // Once more, and confirmed.
    send(&mut ws, map([("limit", "90".into())]));
    let tried = asked(&mut ws, "keep_chats");
    answer(&mut ws, &tried, &[("would_delete", Data::Integer(12))]);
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
    ws.send(SHELL, SHELL, "settings".into());
    let confirms = |ws: &mut Workspace, msg: Data| {
        sent(ws);
        ws.send(SETTINGS, SETTINGS, msg);
        asked(ws, "keep_chats").get("confirm").is_some()
    };
    let keep = |what: &str, on: bool| map([("keep", what.into()), ("on", on.into())]);
    assert!(!confirms(&mut ws, keep("favorites", false)));
    // Still about the favorites, so a longer limit waits with it.
    assert!(!confirms(&mut ws, map([("limit", "365".into())])));
    // On its own it only keeps more.
    assert!(!confirms(&mut ws, keep("filed", true)));
    ws.send(SETTINGS, SETTINGS, "cancel".into());
    ws.send(SETTINGS, SETTINGS, map([("limit", "365".into())]));
    assert!(asked(&mut ws, "keep_chats").get("confirm").is_some());
}

#[test]
fn the_provider_hears_which_chat_the_user_sees() {
    let (_user, mut ws) = opened();
    let seen = |ws: &mut Workspace| {
        let out = sent(ws).into_iter();
        out.filter_map(|msg| msg.get("viewing").cloned())
            .collect::<Vec<_>>()
    };
    tell(&mut ws, map([("open", "b".into())]));
    assert_eq!(seen(&mut ws), [Data::from("b")]);
    let window = |active| {
        map([
            ("topic", "app/window".into()),
            ("value", map([("active", Data::Bool(active))])),
        ])
    };
    ws.send("topic:app/window", SHELL, window(false));
    assert_eq!(seen(&mut ws), [Data::from(false)]);
    // A resize, say, changes nothing.
    ws.send("topic:app/window", SHELL, window(false));
    assert!(ws.take_outbox().is_empty());
    ws.send("topic:app/window", SHELL, window(true));
    assert_eq!(seen(&mut ws), [Data::from("b")]);
    // Behind the list it is not seen, but still open.
    ws.send(SHELL, SHELL, "history".into());
    let behind = asked(&mut ws, "viewing");
    assert_eq!(
        (behind.get("viewing"), behind.get("open")),
        (Some(&false.into()), Some(&"b".into()))
    );
    ws.send(SHELL, SHELL, "new".into());
    assert_eq!(
        asked(&mut ws, "viewing").get("open"),
        Some(&Data::from(false))
    );
    fine(&ws);
}

#[test]
fn a_page_asked_for_before_the_list_closed_is_not_the_next_ones() {
    let (_user, mut ws) = opened();
    tell(&mut ws, map([("go", "f1".into())]));
    let folder = asked(&mut ws, "history");
    assert_eq!(folder.get("history"), Some(&"f1".into()));
    ws.send(SHELL, SHELL, "history".into());
    ws.send(SHELL, SHELL, "history".into());
    let recent = asked(&mut ws, "history");
    assert_eq!(recent.get("history"), Some(&"recent".into()));
    let rows = |id: &str| [("rows", Data::List(vec![row(id, 2, "Today")]))];
    answer(&mut ws, &folder, &rows("late"));
    assert!(!says(&ws, LIST, "Title of late"));
    answer(&mut ws, &recent, &rows("right"));
    assert_eq!(listed(&ws)[..2], ["Today", "Title of right"]);
}

#[test]
fn saved_uis_are_a_tab_of_earlier_chats_and_leave_its_answers_alone() {
    let (_user, mut ws) = opened();
    ws.send(SHELL, SHELL, map([("past", "saved".into())]));
    fine(&ws);
    assert!(ws.slot(LIST).is_none());
    // Asked for by the menu or the keys, the chats come back.
    ws.send(SHELL, SHELL, "find".into());
    ws.send(SHELL, SHELL, "examples".into());
    fine(&ws);
    assert!(says(&ws, LIST, "Plan a weekend"));
}

#[test]
fn the_button_counts_unread_chats_or_has_a_dot_for_examples() {
    let marks = |unread, examples| {
        let (_user, mut ws) = simple();
        ws.set_host("chat", service(1, 9, unread, examples));
        let dots = classed(ws.slot(SHELL).unwrap().view().unwrap(), "unread-dot");
        (says(&ws, SHELL, "2"), dots)
    };
    assert_eq!(marks(2, 1), (true, 0));
    assert_eq!(marks(0, 1), (false, 1));
    assert_eq!(marks(0, 0), (false, 0));
}

/// How many stacks are drawn in `class`.
fn classed(node: &Node, class: &str) -> usize {
    match node {
        Node::Stack(stack) => {
            usize::from(stack.look.class.iter().any(|name| name == class))
                + stack
                    .children
                    .iter()
                    .map(|child| classed(child, class))
                    .sum::<usize>()
        },
        Node::Split(split) => {
            let children = split.panes.iter().flat_map(|pane| &pane.children);
            children.map(|child| classed(child, class)).sum()
        },
        _ => 0,
    }
}

#[test]
fn with_no_chat_the_list_opens_on_the_examples() {
    let (_user, mut ws) = simple();
    let Data::Map(mut shared) = service(1, 0, 0, 1) else {
        panic!("a map");
    };
    shared.insert("copies".into(), Data::List(vec![]));
    ws.set_host("chat", Data::Map(shared));
    ws.take_outbox();
    ws.send(SHELL, SHELL, "history".into());
    fine(&ws);
    assert!(says(&ws, LIST, "Plan a weekend"));
    assert!(sent(&mut ws).iter().all(|msg| msg.get("history").is_none()));
    tell(&mut ws, map([("example", "trip".into())]));
    assert_eq!(
        asked(&mut ws, "show_example").get("show_example"),
        Some(&"trip".into())
    );
    assert!(ws.slot(LIST).is_none());
    // One's own starts from it, in a new chat that is asked at once.
    ws.send(SHELL, SHELL, map([("start_from", "Plan my trip.".into())]));
    fine(&ws);
    let talk = ws
        .slot("shell/agent-chat#talk-1")
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(
        talk.get("waiting")
            .and_then(|waiting| waiting.get("prompt")),
        Some(&"Plan my trip.".into())
    );
    assert!(sent(&mut ws).iter().any(|msg| msg.get("start").is_some()));
}

#[test]
fn the_launcher_opens_the_examples_whatever_chats_there_are() {
    let (_user, mut ws) = simple();
    ws.set_host("chat", service(1, 5, 0, 1));
    ws.send(SHELL, SHELL, "examples".into());
    assert!(says(&ws, LIST, "Plan a weekend"));
    // The next time it opens as usual.
    ws.send(SHELL, SHELL, "history".into());
    ws.send(SHELL, SHELL, "history".into());
    assert!(!says(&ws, LIST, "Plan a weekend"));
    ws.send(SHELL, SHELL, "examples".into());
    assert!(says(&ws, LIST, "Plan a weekend"));
    tell(&mut ws, "read-examples");
    let out = sent(&mut ws);
    assert!(
        out.iter()
            .any(|msg| msg.get("read_examples") == Some(&true.into())),
        "{out:?}"
    );
    assert!(out.iter().all(|msg| msg.get("read").is_none()), "{out:?}");
    fine(&ws);
}

#[test]
fn an_agent_files_a_chat_and_makes_a_folder_but_deleting_asks() {
    let (_user, mut ws) = simple();
    ws.set_host("chat", service(1, 5, 0, 0));
    let mut run = |command: &str, value: &str, asked: bool| {
        let (to, msg) = ws.agent_command(SHELL, command, Some(value), asked)?;
        ws.take_outbox();
        ws.send(&to, &to, msg);
        Ok::<_, String>(sent(&mut ws))
    };
    let moved = run("move_chat", "2:b f1", false).unwrap();
    assert_eq!(
        (moved[0].get("move"), moved[0].get("folder")),
        (Some(&"b".into()), Some(&"f1".into()))
    );
    let out = run("move_chat", "2:b none", false).unwrap();
    assert_eq!(out[0].get("folder"), Some(&false.into()));
    let made = run("new_folder", "Travel", false).unwrap();
    assert_eq!(made[0].get("new_folder"), Some(&"Travel".into()));
    assert!(run("delete_chat", "2:b", false).is_err());
    let told = ws.agent_offers().remove(0).tells.unwrap();
    let Some(Data::List(folders)) = told.get("folders") else {
        panic!("{told:?}");
    };
    assert_eq!(folders[0].get("name"), Some(&"Home".into()));
}

#[test]
fn the_favorites_over_a_new_chat_are_asked_for_at_each_revision() {
    let (_user, mut ws) = simple();
    let favorites = |ws: &mut Workspace| {
        let out = sent(ws);
        let asks = |msg: &&Data| msg.get("history") == Some(&"favorites".into());
        out.iter().filter(asks).count()
    };
    ws.set_host("chat", service(1, 5, 0, 0));
    assert_eq!(favorites(&mut ws), 1);
    ws.set_host("chat", service(1, 5, 2, 0));
    assert_eq!(favorites(&mut ws), 0, "the same revision");
    ws.set_host("chat", service(2, 5, 2, 0));
    assert_eq!(favorites(&mut ws), 1);
    fine(&ws);
}

#[test]
fn a_hit_by_its_title_alone_shows_how_the_chat_ended() {
    let (_user, mut ws) = opened();
    typed(&mut ws, "title");
    let search = asked(&mut ws, "search");
    answer(&mut ws, &search, &[
        ("hits", Data::List(vec![row("x", 2, "Today")])),
        ("seq", search.get("seq").unwrap().clone()),
        ("more", true.into()),
    ]);
    assert_eq!(listed(&ws), ["Title of x"]);
    assert!(says(&ws, LIST, "Reply of x"));
    assert!(says(&ws, LIST, "1+ chats, newest first"));
}

#[test]
fn a_history_that_cannot_be_opened_says_why() {
    let (_user, mut ws) = simple();
    let shared = map([
        ("available", true.into()),
        ("chats", Data::List(vec![])),
        ("history", map([("error", "The disk is full.".into())])),
    ]);
    ws.set_host("chat", shared);
    ws.send(SHELL, SHELL, "history".into());
    ws.send(SHELL, SHELL, "settings".into());
    fine(&ws);
    assert!(says(&ws, LIST, "The disk is full."));
}

#[test]
fn an_answer_after_the_list_closed_is_for_nobody() {
    let (_user, mut ws) = simple();
    ws.set_host("chat", service(1, 5, 0, 0));
    ws.take_outbox();
    ws.send(SHELL, SHELL, "history".into());
    let page = asked(&mut ws, "history");
    ws.take_requests();
    ws.send(SHELL, SHELL, "history".into());
    answer(&mut ws, &page, &[("rows", Data::List(vec![]))]);
    let back = |(_, asked): &(String, Request)| matches!(asked, Request::Grow(Room::Back));
    assert!(ws.take_requests().iter().any(back));
}

/// What thousands of chats cost: the first page's answer, one more page, a
/// key of a search, and a new revision with all of them read:
/// `cargo test --release -p moonframe-core long_history_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn long_history_cost() {
    use std::time::{Duration, Instant};
    let page = |from: usize, count: usize| -> Data {
        let rows =
            (from..from + count).map(|n| row(&format!("c{n}"), 2, &format!("Day {}", n / 7)));
        Data::List(rows.collect())
    };
    for total in [100, 1000, 5000] {
        let (_user, mut ws) = opened();
        let mut pages: Vec<Duration> = Vec::new();
        for from in (0..total).step_by(100) {
            tell(&mut ws, "more");
            let next = asked(&mut ws, "history");
            let fields = [("rows", page(from, 100)), ("next", "n".into())];
            let started = Instant::now();
            answer(&mut ws, &next, &fields);
            pages.push(started.elapsed());
        }
        let mut arrows: Vec<Duration> = (0..200)
            .map(|_| {
                let started = Instant::now();
                tell(&mut ws, map([("msg", "down".into())]));
                started.elapsed()
            })
            .collect();
        let mut streamed: Vec<Duration> = (0..200)
            .map(|n| {
                let shared = service(1, i64::from(n), 0, 0);
                let started = Instant::now();
                ws.set_host("chat", shared);
                started.elapsed()
            })
            .collect();
        // All of them read again: both lists are there until the last page.
        ws.set_host("chat", service(2, 9, 0, 0));
        let mut again = Vec::new();
        for from in (0..total + 100).step_by(100) {
            let out = sent(&mut ws);
            let Some(next) = out.iter().find(|msg| msg.get("history").is_some()) else {
                break;
            };
            let fields = [("rows", page(from, 100)), ("next", "n".into())];
            let started = Instant::now();
            answer(&mut ws, next, &fields);
            again.push(started.elapsed());
        }
        println!(
            "{total} chats read again: {} pages, the slowest {:?}",
            again.len(),
            again.iter().max()
        );
        arrows.sort();
        streamed.sort();
        println!(
            "{total} chats: last page {:?}; an arrow p50 {:?} p95 {:?}; a publish p50 {:?} p95 {:?}",
            pages.last().unwrap(),
            arrows[100],
            arrows[190],
            streamed[100],
            streamed[190]
        );
    }
}
