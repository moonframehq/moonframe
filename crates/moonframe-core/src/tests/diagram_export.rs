//! The Export menu of `diagram-board`: what it asks of the canvas and of the
//! system, and what it says when a file is not saved.

use {super::*, std::collections::BTreeMap};

const BOARD: &str = "window/diagram-board#b";

struct Board {
    ws: Workspace,
    _dir: tempfile::TempDir,
}

impl Board {
    fn open(native: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("mods/window");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("main.luau"),
            r#"local board = use "diagram-board"
            return mod { region = "main", view = function()
                return board { id = "b", pages = {
                    { id = "plan", title = "In/Out: v1", shapes = {
                        { id = "a", kind = "box", x = 0, y = 0, w = 100, h = 40, label = "Cart" } } },
                    { id = "flow", title = "Flow", mermaid = "flowchart LR\n a --> b" },
                    { id = "empty", title = "Empty" },
                } } end }"#,
        )
        .unwrap();
        let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
        let ws = Workspace::open_with_capabilities(
            crate::Roots::profile(app, [], None, None, dir.path().to_owned()),
            false,
            None,
            BTreeMap::from([("diagram".to_owned(), native)]),
        );
        Self { ws, _dir: dir }
    }

    fn tell(&mut self, msg: &str) {
        let lua = mlua::Lua::new();
        let value: mlua::Value = lua.load(format!("return {msg}")).eval().unwrap();
        self.ws.send(BOARD, BOARD, Data::read(&value).unwrap());
        let slot = self.ws.slot(BOARD).expect("the board is drawn");
        assert!(slot.error().is_none(), "{:?}", slot.error());
    }

    /// What is on show, as text to look for things in.
    fn drawn(&self) -> String {
        format!("{:?}", self.ws.slot(BOARD).unwrap().view())
    }

    /// The canvas's `export` prop.
    fn asked(&self) -> Option<Data> {
        fn canvas(node: &Node) -> Option<&crate::node::View> {
            match node {
                Node::View(view) if view.name == "diagram" => Some(view),
                Node::Stack(stack) => stack.children.iter().find_map(canvas),
                _ => None,
            }
        }
        canvas(self.ws.slot(BOARD).unwrap().view().unwrap())
            .expect("a canvas")
            .props
            .get("export")
            .cloned()
    }

    fn picks(&mut self) -> Vec<crate::Pick> {
        self.ws
            .take_requests()
            .into_iter()
            .filter_map(|(from, request)| match request {
                crate::Request::Pick(pick) => {
                    assert_eq!(from, BOARD);
                    Some(pick)
                },
                _ => None,
            })
            .collect()
    }
}

fn field(data: &Option<Data>, key: &str) -> Option<String> {
    data.as_ref()?.get(key)?.as_str().map(str::to_owned)
}

#[test]
fn a_picture_is_asked_for_once_the_user_says_where() {
    let mut board = Board::open(true);
    board.tell(r#"{ page = "plan" }"#);
    board.tell(r#"{ hand_out = "png" }"#);
    let picks = board.picks();
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].kind, crate::PickKind::Save);
    assert_eq!(picks[0].name.as_deref(), Some("In-Out- v1.png"));
    assert_eq!(board.asked(), None);

    board.tell(r#"{ save_export = "png", page = "plan", cancelled = true }"#);
    assert_eq!(board.asked(), None);

    // Another tab came to the front meanwhile: theirs is saved all the same.
    board.tell(r#"{ page = "flow" }"#);
    board.tell(r#"{ save_export = "png", page = "plan", path = "/tmp/plan.png" }"#);
    let asked = board.asked();
    assert_eq!(field(&asked, "format").as_deref(), Some("png"));
    assert_eq!(field(&asked, "to").as_deref(), Some("/tmp/plan.png"));
    board.tell(r#"{ page = "flow" }"#);
    assert_eq!(board.asked(), None, "only its own page is asked");
    board.tell(r#"{ page = "plan" }"#);

    board.tell(r#"{ exported = { error = "the disk is full", format = "png", seq = 1 } }"#);
    assert_eq!(board.asked(), None);
    assert!(board.drawn().contains("the disk is full"));
    board.tell(r#""close-export-problem""#);
    assert!(!board.drawn().contains("the disk is full"));
}

#[test]
fn a_save_whose_tab_was_removed_says_so() {
    let mut board = Board::open(true);
    board.tell(r#"{ save_export = "png", page = "gone", path = "/tmp/gone.png" }"#);
    assert_eq!(board.asked(), None);
    assert!(board.drawn().contains("its tab was removed"));
    board.tell(r#""close-export-problem""#);
    assert!(!board.drawn().contains("its tab was removed"));
    // One still there is only waited for.
    board.tell(r#"{ save_export = "png", page = "plan", path = "/tmp/plan.png" }"#);
    assert!(!board.drawn().contains("was not saved"));
}

#[test]
fn mermaid_is_asked_for_as_the_menu_opens_and_copied_by_the_click() {
    let mut board = Board::open(true);
    board.tell(r#"{ page = "flow" }"#);
    board.tell(r#""export""#);
    assert_eq!(field(&board.asked(), "format").as_deref(), Some("mermaid"));
    board.tell(r#"{ exported = { text = "THE TEXT", format = "mermaid", seq = "1/flow" } }"#);
    assert!(board.drawn().contains(r#"copy: Some("THE TEXT")"#));
    // The diagram changed: what was told goes, and the new text comes.
    board.tell(r#"{ exported = { error = "changed", format = "mermaid", seq = "1/flow" } }"#);
    assert!(!board.drawn().contains("THE TEXT"));
    assert!(!board.drawn().contains("was not saved"));
    board.tell(r#"{ exported = { text = "THE TEXT", format = "mermaid", seq = "1/flow" } }"#);
    // Another tab is asked for its own.
    board.tell(r#"{ page = "plan" }"#);
    assert!(!board.drawn().contains("THE TEXT"));
    let asked = board.asked().unwrap();
    assert_eq!(asked.get("seq"), Some(&Data::from("1/plan")));
    board.tell(r#"{ exported = { text = "LATE", format = "mermaid", seq = "1/flow" } }"#);
    assert!(!board.drawn().contains("LATE"));
    board.tell(r#"{ page = "flow" }"#);
    board.tell(r#"{ hand_out = "mermaid" }"#);
    assert!(!board.drawn().contains("THE TEXT"));
    assert_eq!(board.asked(), None);
    assert!(board.picks().is_empty());

    // Asked again after a reload, it has a number the canvas has not done.
    board.ws.reload();
    board.tell(r#""export""#);
    let asked = board.asked().unwrap();
    assert_eq!(asked.get("seq"), Some(&Data::from("2/flow")));
}

#[test]
fn another_mod_cannot_pass_off_text_to_copy() {
    let mut board = Board::open(true);
    board.tell(r#"{ page = "flow" }"#);
    board.tell(r#""export""#);
    let lua = mlua::Lua::new();
    let forged = r#"return { exported = { text = "FORGED", format = "mermaid", seq = "1/flow" } }"#;
    let forged = Data::read(&lua.load(forged).eval().unwrap()).unwrap();
    board.ws.send("notes", BOARD, forged);
    assert!(!board.drawn().contains("FORGED"));
}

#[test]
fn a_canvas_that_cannot_export_has_no_button() {
    assert!(Board::open(true).drawn().contains("\"Export\""));
    assert!(!Board::open(false).drawn().contains("\"Export\""));
}
