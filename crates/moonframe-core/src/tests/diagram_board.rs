//! The `diagram-board` component: what the user does, over pages an agent
//! rewrites, and what the agent reads of it.

use {super::*, std::collections::BTreeMap};

const BOARD: &str = "window/diagram-board#b";

/// Two linked boxes, the second on a layer of its own.
const PLAN: &str = r#"{ id = "plan", title = "Plan",
    layers = { { id = "core", title = "Core" }, { id = "extra", title = "Extra" } },
    shapes = {
        { id = "a", kind = "box", x = 0, y = 0, w = 100, h = 40, label = "Cart" },
        { id = "z", kind = "box", x = 200, y = 0, w = 100, h = 40, label = "Till", layer = "extra" },
    }, links = { { id = "l", from = "a", to = "z" } } }"#;

struct Board {
    ws: Workspace,
    dir: tempfile::TempDir,
}

impl Board {
    fn open(pages: &str, native: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        write_window(dir.path(), pages);
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
        let ws = Workspace::open_with_capabilities(
            crate::Roots::profile(app, [], None, None, dir.path().to_owned()),
            false,
            None,
            BTreeMap::from([("diagram".to_owned(), native)]),
        );
        Self { ws, dir }
    }

    fn tell(&mut self, msg: &str) {
        let lua = mlua::Lua::new();
        let value: mlua::Value = lua.load(format!("return {msg}")).eval().unwrap();
        self.ws.send(BOARD, BOARD, Data::read(&value).unwrap());
    }

    /// The agent saves its file again.
    fn rewrite(&mut self, pages: &str) {
        write_window(self.dir.path(), pages);
        self.ws.reload();
    }

    /// What an agent's `look` says of the canvas, everything drawn cleanly.
    fn look(&self) -> String {
        let slot = self.ws.slot(BOARD).expect("the board is drawn");
        assert!(slot.error().is_none(), "{:?}", slot.error());
        let problems: Vec<_> = self
            .ws
            .problems()
            .into_iter()
            .filter(|problem| format!("{problem:?}").contains("diagram-board"))
            .collect();
        assert!(problems.is_empty(), "{problems:?}");
        let tree = self
            .ws
            .view_tree("window", &|_| true, &|_, _| None)
            .unwrap();
        tree.nodes
            .iter()
            .find(|node| node.role == "view")
            .and_then(|node| node.value.clone())
            .expect("the board draws a diagram")
    }
}

fn write_window(user: &Path, pages: &str) {
    let folder = user.join("mods/window");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("main.luau"),
        format!(
            r#"local board = use "diagram-board"
            return mod {{ region = "main", agents = true, view = function()
                return board {{ id = "b", pages = {{ {pages} }} }} end }}"#
        ),
    )
    .unwrap();
}

#[test]
fn a_rewrite_keeps_what_the_user_changed_until_it_changes_the_same() {
    let mut board = Board::open(PLAN, true);
    board.tell(r#"{ moved = { { id = "a", x = 70, y = 90 } } }"#);
    board.tell(r#"{ edited = { id = "a", label = "Basket" } }"#);
    board.tell(r#"{ created = { kind = "box", x = 5, y = 6, w = 70, h = 30 } }"#);
    assert!(board.look().contains(r#"a box "Basket" at 70,90"#));

    // A new fill leaves the place and the name the user gave.
    board.rewrite(&PLAN.replace(r#"label = "Cart""#, r##"label = "Cart", fill = "#aabbcc""##));
    let look = board.look();
    assert!(
        look.contains(r##"a box "Basket" at 70,90 size 100x40 fill #aabbcc"##),
        "{look}"
    );
    assert!(look.contains(r#"u1 box "Box" at 5,6"#), "{look}");

    // Asked to rename it, the agent's name wins; the place is still the user's.
    board.rewrite(&PLAN.replace("Cart", "Order"));
    let look = board.look();
    assert!(look.contains(r#"a box "Order" at 70,90"#), "{look}");
}

#[test]
fn an_agent_takes_over_or_removes_what_the_user_drew() {
    let mut board = Board::open(PLAN, true);
    board.tell(r#"{ created = { kind = "box", x = 5, y = 6, w = 70, h = 30 } }"#);
    let ours = r#"{ id = "u1", kind = "box", x = 300, y = 6, w = 70, h = 30, label = "Mine" }, { id = "z""#;
    board.rewrite(&PLAN.replace(r#"{ id = "z""#, ours));
    assert!(board.look().contains(r#"u1 box "Mine" at 300,6"#));
    // Theirs to edit still.
    board.tell(r#"{ edited = { id = "u1", label = "Yours" } }"#);
    assert!(board.look().contains(r#"u1 box "Yours" at 300,6"#));

    board.rewrite(&PLAN.replace("links = {", r#"remove = { "u1" }, links = {"#));
    assert!(!board.look().contains("u1"));
}

#[test]
fn undo_and_redo_take_a_gesture_whole() {
    let mut board = Board::open(PLAN, true);
    board.tell(r#"{ connected = { from = "z", to = "a" } }"#);
    let before = board.look();
    assert!(before.contains("z -> a"));
    board.tell(r#"{ deleted = { "a", "l" } }"#);
    let after = board.look();
    assert!(!after.contains("Cart") && !after.contains("->"), "{after}");
    board.tell(r#""undo""#);
    assert_eq!(board.look(), before);
    board.tell(r#""redo""#);
    assert_eq!(board.look(), after);
}

#[test]
fn a_hidden_layer_takes_its_shapes_and_links_and_new_ones_never_land_on_it() {
    let mut board = Board::open(PLAN, true);
    board.tell(r#"{ layer = "extra" }"#);
    board.tell(r#"{ hide = "extra", hidden = true }"#);
    let look = board.look();
    assert!(look.contains("1 shapes, 0 links"), "{look}");
    board.tell(r#"{ created = { kind = "sticky", x = 0, y = 0, w = 70, h = 30 } }"#);
    assert!(board.look().contains("layer core selected"));
    board.tell(r#"{ move_to = "extra" }"#);
    assert!(board.look().contains("3 shapes, 1 links"));
}

#[test]
fn a_removed_layer_leaves_its_shapes() {
    let mut board = Board::open(PLAN, true);
    board.tell(r#""add-layer""#);
    board.tell(r#"{ created = { kind = "box", x = 0, y = 0, w = 70, h = 30 } }"#);
    assert!(board.look().contains("u2 box"));
    board.tell(r#"{ drop_layer = "layer1" }"#);
    assert!(board.look().contains("u2 box"));
}

#[test]
fn a_page_the_agent_adds_shows_and_the_users_own_close_and_come_back() {
    let mut board = Board::open(PLAN, true);
    let two = format!(
        r#"{PLAN}, {{ id = "data", title = "Data", shapes = {{
            {{ id = "d", kind = "box", x = 0, y = 0, w = 100, h = 40, label = "Orders" }} }} }}"#
    );
    board.rewrite(&two);
    assert!(board.look().contains("Orders"));
    board.tell(r#"{ page = "plan" }"#);
    // Saved again, it does not pull the user away from the tab they picked.
    board.rewrite(&two);
    assert!(board.look().contains("Cart"));

    board.tell(r#""add-page""#);
    board.tell(r#"{ created = { kind = "text", x = 0, y = 0, w = 70, h = 30 } }"#);
    assert!(board.look().starts_with("b-page1: 1 shapes"));
    board.tell(r#"{ close_page = "page1" }"#);
    assert!(board.look().contains("Cart"));
    board.tell(r#""undo""#);
    assert!(board.look().starts_with("b-page1: 1 shapes"));
}

#[test]
fn a_tab_keeps_the_users_name_until_the_agent_renames_it() {
    let mut board = Board::open(PLAN, true);
    let tab = |board: &Board, name: &str| {
        let tree = board
            .ws
            .view_tree("window", &|_| true, &|_, _| None)
            .unwrap();
        tree.nodes.iter().any(|node| node.name == name)
    };
    for (from, to) in [("Plan", "Draft"), ("Draft", "Final")] {
        board.tell(r#"{ name = "plan" }"#);
        board.tell(&format!(
            r#"{{ rename = "plan", base = "{from}", value = " {to} " }}"#
        ));
        assert!(tab(&board, to), "{to}");
    }
    board.rewrite(&PLAN.replace(r#""Plan""#, r#""Version 2""#));
    assert!(tab(&board, "Version 2"));
}

#[test]
fn a_build_without_the_native_canvas_draws_the_luau_one() {
    let board = Board::open(PLAN, false);
    let key = "window/diagram-board#b/diagram#b-plan";
    let slot = board.ws.slot(key).expect("the Luau canvas is drawn");
    assert!(slot.error().is_none(), "{:?}", slot.error());
}

#[test]
fn an_edit_the_agent_wrote_over_never_comes_back() {
    let mut board = Board::open(PLAN, true);
    board.tell(r#"{ moved = { { id = "a", x = 70, y = 90 } } }"#);
    board.tell(r#"{ hide = "extra", hidden = true }"#);
    board.rewrite(
        &PLAN
            .replace(
                r#"{ id = "a", kind = "box", x = 0"#,
                r#"{ id = "a", kind = "box", x = 100"#,
            )
            .replace(r#"title = "Extra""#, r#"title = "Extra", hidden = true"#),
    );
    assert!(board.look().contains(r#""Cart" at 100,90"#));
    // The very values the user's edits replaced.
    board.rewrite(PLAN);
    let look = board.look();
    assert!(look.contains(r#""Cart" at 0,90"#), "{look}");
    assert!(look.contains("2 shapes"), "{look}");
}

#[test]
fn what_the_user_adds_never_takes_an_id_in_use() {
    let pages = r#"{ id = "page3", title = "Mine", layers = { { id = "layer4", title = "One" } },
        remove = { "u2" }, shapes = {
        { id = "u1", kind = "box", x = 0, y = 0, w = 100, h = 40, label = "Cart" } } }"#;
    let mut board = Board::open(pages, true);
    board.tell(r#"{ created = { kind = "box", x = 5, y = 6, w = 70, h = 30 } }"#);
    let look = board.look();
    assert!(look.contains("2 shapes"), "{look}");
    assert!(look.contains(r#"u3 box "Box" at 5,6"#), "{look}");
    board.tell(r#""add-layer""#);
    board.tell(r#"{ created = { kind = "box", x = 5, y = 6, w = 70, h = 30 } }"#);
    assert!(board.look().contains("layer layer5"));

    let mut board = Board::open(&pages.replace("page3", "page1"), true);
    board.tell(r#""add-page""#);
    assert!(board.look().starts_with("b-page2: 0 shapes"));
}

#[test]
fn undoing_a_closed_tab_leaves_the_ones_added_since() {
    let mut board = Board::open(PLAN, true);
    board.tell(r#""add-page""#);
    board.tell(r#"{ close_page = "page1" }"#);
    board.tell(r#""add-page""#);
    board.tell(r#""undo""#);
    assert!(board.look().starts_with("b-page1:"));
    board.tell(r#"{ page = "page2" }"#);
    assert!(board.look().starts_with("b-page2:"));
    board.tell(r#""redo""#);
    board.tell(r#"{ page = "page1" }"#);
    assert!(board.look().starts_with("b-plan:"));
}

/// `count` boxes, as the agent lists them, and a message that moves them all.
fn many(count: usize) -> (String, impl Fn(usize) -> String) {
    let shapes: String = (0..count)
        .map(|n| format!(r#"{{ id = "s{n}", kind = "box", x = {n}, y = 0, w = 90, h = 40 }},"#))
        .collect();
    let page = format!(
        r#"{{ id = "big", shapes = {{ {shapes} }}, links = {{ {{ id = "last", from = "s0", to = "s1" }} }} }}"#
    );
    (page, move |by| {
        let moved: String = (0..count)
            .map(|n| format!(r#"{{ id = "s{n}", x = {}, y = {by} }},"#, n + by))
            .collect();
        format!("{{ moved = {{ {moved} }} }}")
    })
}

#[test]
fn undo_gives_way_before_a_large_diagram_can_no_longer_be_saved() {
    let (page, moved) = many(650);
    let mut board = Board::open(&page, true);
    for by in 1..=3 {
        board.tell(&moved(by * 10));
        let state = board.ws.slot(BOARD).unwrap().state().unwrap();
        assert!(state.is_ok(), "{by}: {:?}", state.err());
    }
    // Small steps after it can be undone again.
    board.tell(r#"{ moved = { { id = "s0", x = 7, y = 8 } } }"#);
    assert!(board.look().contains("s0 box at 7,8"));
    board.tell(r#""undo""#);
    assert!(board.look().contains("s0 box at 30,30"));
}

#[test]
fn an_agent_is_told_of_the_selection_however_large_the_diagram() {
    let (page, _) = many(650);
    let mut board = Board::open(&page, true);
    assert!(!board.look().contains("s649 "));
    board.tell(r#"{ selected = { "s649", "last" } }"#);
    let look = board.look();
    assert!(look.contains("s649 box at 649,0 size 90x40 selected"));
    assert!(look.contains("last s0 -> s1 selected"));
    assert!(look.len() <= 16 * 1024 && look.contains("\n… "), "{look}");
}
