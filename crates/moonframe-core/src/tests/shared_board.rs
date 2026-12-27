//! `diagram-board` on a shared board: two windows show one, played here by
//! the `boards` provider's messages.

mod threads;

use {super::*, std::collections::BTreeMap};

const ONE: &str = "window-1/diagram-board#b";
const TWO: &str = "window-2/diagram-board#b";

/// A table as a view would write it.
fn data(table: &str) -> Data {
    let lua = mlua::Lua::new();
    let value: mlua::Value = lua.load(format!("return {table}")).eval().unwrap();
    Data::read(&value).unwrap()
}

fn open() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    for name in ["window-1", "window-2"] {
        let folder = dir.path().join("mods").join(name);
        fs::create_dir_all(&folder).unwrap();
        let source = r#"local board = use "diagram-board"
            return mod { region = "main", agents = true, view = function()
                return board { id = "b", board = "flow" } end }"#;
        fs::write(folder.join("main.luau"), source).unwrap();
    }
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut ws = Workspace::open_with_capabilities(
        crate::Roots::profile(app, [], None, None, dir.path().to_owned()),
        false,
        None,
        BTreeMap::from([("diagram".to_owned(), true)]),
    );
    assert!(look(&ws, "window-1").contains("which isn't here"));
    ws.set_host("boards", Data::map([("available", true.into())]));
    (dir, ws)
}

/// What the views told the provider since, as Luau.
fn sent(ws: &mut Workspace) -> Vec<(String, String)> {
    let mut out = ws.take_outbox();
    out.retain(|(to, ..)| to == "boards");
    out.into_iter()
        .map(|(_, from, msg)| (from, msg.to_luau_line(10_000)))
        .collect()
}

fn hear(ws: &mut Workspace, to: &str, table: &str) {
    ws.send("provider:boards", to, data(table));
}

fn tell(ws: &mut Workspace, view: &str, table: &str) {
    ws.send(view, view, data(table));
}

fn look(ws: &Workspace, window: &str) -> String {
    let slot = ws.slot(&format!("{window}/diagram-board#b")).unwrap();
    assert!(slot.error().is_none(), "{:?}", slot.error());
    let tree = ws.view_tree(window, &|_| true, &|_, _| None).unwrap();
    let texts: Vec<String> = tree
        .nodes
        .iter()
        .map(|node| node.value.clone().unwrap_or_else(|| node.name.clone()))
        .collect();
    texts.join("\n")
}

fn shape(id: &str, x: i64, label: &str) -> String {
    format!(
        r#"{{ id = "{id}", kind = "shape", order = "{id}", by = "you", fields = {{ page = "p",
            kind = "box", x = {x}, y = 0, w = 90, h = 40, label = "{label}" }} }}"#
    )
}

/// All of the board, for the view with that number.
fn whole(view: u32) -> String {
    format!(
        r#"{{ board = {{ id = "flow", state = "ready", title = "Flow", kind = "diagram",
            revision = 3, view = {view}, removed = {{}}, items = {{
            {{ id = "p", kind = "page", order = "1", fields = {{ title = "Checkout" }} }}, {}, {} }} }} }}"#,
        shape("a", 5, "Cart"),
        shape("b", 300, "Till")
    )
}

/// What a later revision changed.
fn news(revision: u32, items: &str, removed: &str) -> String {
    format!(
        r#"{{ board = {{ id = "flow", state = "ready", since = {}, revision = {revision},
            items = {{ {items} }}, removed = {{ {removed} }} }} }}"#,
        revision - 1
    )
}

fn shown() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = open();
    let asked = sent(&mut ws);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(
        asked
            .iter()
            .all(|(_, msg)| msg.contains("watch = \"flow\""))
    );
    hear(&mut ws, ONE, &whole(1));
    hear(&mut ws, TWO, &whole(2));
    (dir, ws)
}

#[test]
fn a_change_shows_at_once_and_stays_as_the_board_has_it() {
    let (_dir, mut ws) = shown();
    assert!(
        look(&ws, "window-1").contains(r#"a box "Cart" at 5,0"#),
        "{}",
        look(&ws, "window-1")
    );
    tell(
        &mut ws,
        ONE,
        r#"{ moved = { { id = "a", x = 70, y = 9 } } }"#,
    );
    let told = sent(&mut ws);
    assert_eq!(told.len(), 1, "{told:?}");
    let msg = &told[0].1;
    for part in ["seen = 3", r#"op = "set""#, "x = 70", r#"id = "1-1""#] {
        assert!(msg.contains(part), "{part}: {msg}");
    }
    // Before any answer, here and not in the other window.
    assert!(look(&ws, "window-1").contains(r#""Cart" at 70,9"#));
    assert!(look(&ws, "window-2").contains(r#""Cart" at 5,0"#));

    // Another's change comes first: both stand.
    hear(&mut ws, ONE, &news(4, &shape("a", 5, "Basket"), ""));
    assert!(look(&ws, "window-1").contains(r#""Basket" at 70,9"#));
    // Answered before the board tells: still there.
    hear(
        &mut ws,
        ONE,
        r#"{ changed = { id = "1-1", revision = 5 } }"#,
    );
    assert!(look(&ws, "window-1").contains(r#""Basket" at 70,9"#));
    hear(&mut ws, ONE, &news(5, &shape("a", 71, "Basket"), ""));
    assert!(
        look(&ws, "window-1").contains(r#""Basket" at 71,0"#),
        "the board's own now"
    );
}

#[test]
fn a_refused_change_goes_back_and_says_why() {
    let (_dir, mut ws) = shown();
    tell(&mut ws, ONE, r#"{ edited = { id = "a", label = "Mine" } }"#);
    assert!(look(&ws, "window-1").contains(r#"a box "Mine""#));
    hear(&mut ws, ONE, &news(4, &shape("a", 5, "Theirs"), ""));
    hear(
        &mut ws,
        ONE,
        r#"{ changed = { id = "1-1", error = "`label` of `a` was changed at revision 4, after the 3 you saw. Nothing was done" } }"#,
    );
    let look = look(&ws, "window-1");
    assert!(look.contains(r#"a box "Theirs""#), "{look}");
    assert!(
        look.contains("Someone else had just changed that"),
        "{look}"
    );
}

#[test]
fn what_two_views_draw_never_has_one_id() {
    let (_dir, mut ws) = shown();
    for view in [ONE, TWO] {
        tell(
            &mut ws,
            view,
            r#"{ created = { kind = "box", x = 5, y = 6, w = 70, h = 30 } }"#,
        );
    }
    let told = sent(&mut ws);
    assert!(told[0].1.contains(r#"id = "u1-1""#), "{told:?}");
    assert!(told[1].1.contains(r#"id = "u2-1""#), "{told:?}");
    // The page has no layer of its own to put it on.
    assert!(!told[0].1.contains("layer"), "{told:?}");
    assert!(look(&ws, "window-1").contains(r#"u1-1 box "Box" at 5,6"#));
}

#[test]
fn a_removed_shape_takes_its_links_and_undo_is_asked_for() {
    let (_dir, mut ws) = shown();
    tell(&mut ws, ONE, r#"{ connected = { from = "a", to = "b" } }"#);
    assert!(look(&ws, "window-1").contains("a -> b"));
    tell(&mut ws, ONE, r#"{ deleted = { "b" } }"#);
    let look_now = look(&ws, "window-1");
    assert!(
        !look_now.contains("Till") && !look_now.contains("->"),
        "{look_now}"
    );
    sent(&mut ws);
    tell(&mut ws, ONE, r#""undo""#);
    let told = sent(&mut ws);
    assert!(told[0].1.contains("undo = \"1-"), "{told:?}");
}

#[test]
fn layers_and_pages_are_the_boards() {
    let (_dir, mut ws) = shown();
    tell(&mut ws, ONE, r#""add-layer""#);
    let told = sent(&mut ws);
    // The one it seemed to have, and the new one.
    assert_eq!(
        told[0].1.matches(r#"kind = "layer""#).count(),
        2,
        "{told:?}"
    );
    tell(
        &mut ws,
        ONE,
        r#"{ created = { kind = "box", x = 5, y = 6, w = 70, h = 30 } }"#,
    );
    assert!(sent(&mut ws)[0].1.contains(r#"layer = "layer1-1""#));
    tell(&mut ws, ONE, r#"{ name = "p" }"#);
    tell(
        &mut ws,
        ONE,
        r#"{ rename = "p", base = "Checkout", value = "Pay" }"#,
    );
    assert!(sent(&mut ws)[0].1.contains(r#"title = "Pay""#));
    assert!(look(&ws, "window-1").contains("Pay"));
    tell(&mut ws, ONE, r#""add-page""#);
    assert!(sent(&mut ws)[0].1.contains(r#"kind = "page""#));
    assert!(look(&ws, "window-1").contains("0 shapes"));
    // A page another adds does not take this window away.
    hear(
        &mut ws,
        TWO,
        &news(
            4,
            r#"{ id = "q", kind = "page", order = "2", fields = { title = "New" } }"#,
            "",
        ),
    );
    assert!(look(&ws, "window-2").contains("Cart"));
}

#[test]
fn an_empty_board_gets_a_page_as_something_is_drawn() {
    let (_dir, mut ws) = open();
    sent(&mut ws);
    hear(
        &mut ws,
        ONE,
        r#"{ board = { id = "flow", state = "ready", revision = 0, view = 1, items = {}, removed = {} } }"#,
    );
    tell(
        &mut ws,
        ONE,
        r#"{ created = { kind = "box", x = 5, y = 6, w = 70, h = 30 } }"#,
    );
    let told = sent(&mut ws);
    let (page, shape) = (
        told[0].1.find(r#"kind = "page""#),
        told[0].1.find(r#"kind = "shape""#),
    );
    assert!(page.is_some() && page < shape, "{told:?}");
}

#[test]
fn it_says_what_it_waits_for_and_asks_again() {
    let (_dir, mut ws) = open();
    sent(&mut ws);
    assert!(look(&ws, "window-1").contains("Opening the board"));
    hear(
        &mut ws,
        ONE,
        r#"{ board = { id = "flow", state = "asking" } }"#,
    );
    assert!(look(&ws, "window-1").contains("Another chat made this board"));
    hear(
        &mut ws,
        ONE,
        r#"{ board = { id = "flow", state = "refused", error = "no" } }"#,
    );
    assert!(look(&ws, "window-1").contains("Try again"));
    tell(&mut ws, ONE, r#""watch""#);
    assert!(sent(&mut ws)[0].1.contains("watch"));
}

#[test]
fn another_board_is_asked_for_as_the_agent_names_it() {
    let (dir, mut ws) = shown();
    let file = dir.path().join("mods/window-1/main.luau");
    let source = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        source.replace(r#"board = "flow""#, r#"board = "other""#),
    )
    .unwrap();
    ws.reload();
    let told = sent(&mut ws);
    assert!(
        told.iter()
            .any(|(from, msg)| from == ONE && msg.contains(r#"watch = "other""#)),
        "{told:?}"
    );
}

#[test]
fn what_others_draw_is_kept_in_view_and_what_the_user_draws_is_not() {
    let (_dir, mut ws) = shown();
    fn camera(node: &Node) -> Option<Data> {
        match node {
            Node::View(view) => view.props.get("camera").cloned(),
            Node::Stack(stack) => stack.children.iter().find_map(camera),
            _ => None,
        }
    }
    let kept = |ws: &Workspace| {
        let camera = camera(ws.slot(ONE).unwrap().view().unwrap())?;
        camera.get("keep_fit")?;
        camera.get("seq").cloned()
    };
    assert_eq!(kept(&ws), None);
    hear(&mut ws, ONE, &news(4, &shape("c", 600, "Mine"), ""));
    assert_eq!(kept(&ws), None);
    let theirs = shape("d", 900, "Theirs").replace("\"you\"", "\"simple/window-2\"");
    hear(&mut ws, ONE, &news(5, &theirs, ""));
    let first = kept(&ws);
    assert!(first.is_some());
    // Asked for once a change, not again as the view is drawn anew.
    tell(&mut ws, ONE, r#"{ selected = { "a" } }"#);
    assert_eq!(kept(&ws), first);
    tell(&mut ws, ONE, r#""fit""#);
    assert_eq!(kept(&ws), None);
}

#[test]
fn a_window_someone_sent_shows_its_board_as_it_was_and_theirs_to_change() {
    let sent_to = tempfile::tempdir().unwrap();
    let window = sent_to.path().join("trip/window");
    fs::create_dir_all(&window).unwrap();
    let source = r#"local board = use "diagram-board"
        return mod { view = function() return board { id = "b", board = "flow" } end }"#;
    fs::write(window.join("main.luau"), source).unwrap();
    // As `moonframe-boards` writes it (`copied.rs`).
    let items = "page\tp\ttitle=sCheckout\n\
        shape\ta\tpage=sp\tkind=sbox\tx=n5\ty=n0\tw=n90\th=n40\tlabel=s100%25 Cart\n\
        shape\tb\tpage=sp\tkind=sbox\tx=n300\ty=n0\tw=n90\th=n40\tlabel=sTill\n\
        link\ta-b\tpage=sp\tfrom=sa\tto=sb\tdashed=btrue\n";
    let state = serde_json::json!({ "#shown/diagram-board#b": {
        "board": "flow", "held": "flow:1", "status": "ready", "seen": { "p": true },
        "undo": [], "sent": { "board": "flow", "items": items },
    } });
    fs::write(sent_to.path().join("trip/state.json"), state.to_string()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let host = dir.path().join("mods/host");
    fs::create_dir_all(&host).unwrap();
    let source =
        r#"return mod { view = function() return ui.mount { "received:trip", id = "shown" } end }"#;
    fs::write(host.join("main.luau"), source).unwrap();
    let entries = crate::entries::Entries::default();
    entries.add_received("trip", window).unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut ws = Workspace::open_with_capabilities(
        entries.apply(crate::Roots::profile(
            app,
            [],
            None,
            None,
            dir.path().to_owned(),
        )),
        false,
        None,
        BTreeMap::from([("diagram".to_owned(), true)]),
    );
    let key = "received:trip#shown/diagram-board#b";
    let drawn = |ws: &Workspace| {
        let slot = ws.slot(key).unwrap();
        assert!(slot.error().is_none(), "{:?}", slot.error());
        format!("{:?}", slot.view().unwrap())
    };
    for part in ["100% Cart", "Till", "Checkout", "a-b"] {
        assert!(drawn(&ws).contains(part), "{part}: {}", drawn(&ws));
    }
    ws.send(
        key,
        key,
        data(r#"{ edited = { id = "b", label = "Shop" } }"#),
    );
    assert!(drawn(&ws).contains("Shop"), "{}", drawn(&ws));
    ws.send(key, key, "undo".into());
    assert!(drawn(&ws).contains("Till"));
    assert!(
        sent(&mut ws).is_empty(),
        "no board of the reader's is asked for"
    );
}

#[test]
fn all_of_it_told_again_keeps_what_the_user_did() {
    let (_dir, mut ws) = shown();
    tell(
        &mut ws,
        ONE,
        r#"{ moved = { { id = "a", x = 70, y = 9 } } }"#,
    );
    sent(&mut ws);
    // Too much changed at once: no `since`, nor a number for the view.
    let again = whole(1).replace("view = 1, ", "").replace("Till", "Shop");
    hear(
        &mut ws,
        ONE,
        &again.replace("revision = 3", "revision = 900"),
    );
    let now = look(&ws, "window-1");
    assert!(
        now.contains(r#""Cart" at 70,9"#) && now.contains("Shop"),
        "{now}"
    );
    tell(
        &mut ws,
        ONE,
        r#"{ created = { kind = "box", x = 5, y = 6, w = 70, h = 30 } }"#,
    );
    let told = sent(&mut ws);
    assert!(told[0].1.contains(r#"id = "1-"#), "{told:?}");
    assert!(told[0].1.contains("seen = 900"), "{told:?}");
}

#[test]
fn a_board_it_showed_before_is_not_heard() {
    let (_dir, mut ws) = shown();
    let before = look(&ws, "window-1");
    let other = whole(9).replace(r#"id = "flow""#, r#"id = "other""#);
    hear(&mut ws, ONE, &other.replace("Cart", "Wrong"));
    assert_eq!(look(&ws, "window-1"), before);
}

#[test]
fn each_page_has_layers_of_its_own() {
    let (_dir, mut ws) = shown();
    let page = r#"{ id = "q", kind = "page", order = "2", fields = { title = "Other" } }"#;
    hear(&mut ws, ONE, &news(4, page, ""));
    let draw = r#"{ created = { kind = "box", x = 5, y = 6, w = 70, h = 30 } }"#;
    tell(&mut ws, ONE, r#""add-layer""#);
    assert!(sent(&mut ws)[0].1.contains(r#"id = "p-base""#));
    // Another page has none yet, whatever the first has.
    tell(&mut ws, ONE, r#"{ page = "q" }"#);
    tell(&mut ws, ONE, draw);
    let told = sent(&mut ws);
    assert!(told[0].1.contains(r#"page = "q""#), "{told:?}");
    assert!(!told[0].1.contains("layer"), "{told:?}");
    tell(&mut ws, ONE, r#""add-layer""#);
    let told = sent(&mut ws);
    assert!(told[0].1.contains(r#"id = "q-base""#), "{told:?}");
    assert_eq!(told[0].1.matches(r#"op = "put""#).count(), 2, "{told:?}");
}

#[test]
fn pages_given_instead_of_a_board_are_the_users_to_change() {
    let (dir, mut ws) = shown();
    tell(&mut ws, ONE, r#"{ selected = { "a" } }"#);
    let file = dir.path().join("mods/window-1/main.luau");
    let source = fs::read_to_string(&file).unwrap();
    let pages = r#"pages = { { id = "p", title = "Own", shapes = {
        { id = "a", kind = "box", x = 1, y = 2, w = 90, h = 40, label = "Mine" } } } }"#;
    fs::write(&file, source.replace(r#"board = "flow""#, pages)).unwrap();
    ws.reload();
    let told = sent(&mut ws);
    assert!(
        told.iter()
            .any(|(from, msg)| from == ONE && msg.contains("leave = true")),
        "{told:?}"
    );
    // What the board still says is not of these pages.
    hear(&mut ws, ONE, &news(4, &shape("c", 600, "Late"), ""));
    tell(
        &mut ws,
        ONE,
        r#"{ moved = { { id = "a", x = 70, y = 9 } } }"#,
    );
    let now = look(&ws, "window-1");
    assert!(now.contains(r#""Mine" at 70,9"#), "{now}");
    assert!(!now.contains("Late"), "{now}");
    assert!(sent(&mut ws).is_empty(), "the board hears nothing of it");
    tell(&mut ws, ONE, r#""undo""#);
    assert!(look(&ws, "window-1").contains(r#""Mine" at 1,2"#));
    // The board again, as it is there.
    fs::write(&file, source).unwrap();
    ws.reload();
    let told = sent(&mut ws);
    assert!(
        told.iter().any(|(_, msg)| msg.contains("watch = \"flow\"")),
        "{told:?}"
    );
}

#[test]
fn a_gesture_of_too_much_is_refused_before_it_shows() {
    let (_dir, mut ws) = shown();
    // As much as one message holds at a time.
    for (revision, some) in [(4, 0..450), (5, 450..901)] {
        let shapes: String = some
            .map(|n| shape(&format!("s{n}"), n, "Many") + ",")
            .collect();
        hear(&mut ws, ONE, &news(revision, &shapes, ""));
    }
    let delete = |count: usize| {
        let ids: String = (0..count).map(|n| format!("\"s{n}\",")).collect();
        format!("{{ deleted = {{ {ids} }} }}")
    };
    tell(&mut ws, ONE, &delete(901));
    let now = look(&ws, "window-1");
    assert!(
        now.contains("too much at once") && now.contains("903 shapes"),
        "{now}"
    );
    assert!(sent(&mut ws).is_empty());
    // As much as one change takes goes, and the note with it.
    tell(&mut ws, ONE, &delete(900));
    let now = look(&ws, "window-1");
    assert!(!now.contains("too much") && now.contains("s900"), "{now}");
    assert_eq!(sent(&mut ws).len(), 1);
}

#[test]
fn a_full_page_still_draws_and_takes_no_more() {
    let (_dir, mut ws) = shown();
    let many = |ws: &mut Workspace, revision, some: std::ops::Range<i64>| {
        let shapes: String = some
            .map(|n| shape(&format!("s{n}"), n, "Many") + ",")
            .collect();
        hear(ws, ONE, &news(revision, &shapes, ""));
    };
    // Nine values each, with the two there were: the most a page may have.
    let most = 9_500 / 9 - 2;
    many(&mut ws, 4, 0..500);
    many(&mut ws, 5, 500..most);
    let full = format!("{} shapes", most + 2);
    assert!(look(&ws, "window-1").contains(&full));
    let select: String = (0..most).map(|n| format!("\"s{n}\",")).collect();
    tell(&mut ws, ONE, &format!("{{ selected = {{ {select} }} }}"));
    assert!(look(&ws, "window-1").contains(&full));
    // The user draws one more: it is said, not sent, and all still draws.
    tell(
        &mut ws,
        ONE,
        r#"{ created = { id = "new", kind = "box", x = 1, y = 1, w = 90, h = 40, label = "" } }"#,
    );
    let now = look(&ws, "window-1");
    assert!(now.contains("page is full") && now.contains(&full), "{now}");
    assert!(sent(&mut ws).is_empty());
    // Were there more, those that fit would show.
    many(&mut ws, 6, most..most + 300);
    assert!(look(&ws, "window-1").contains(&full));
}
