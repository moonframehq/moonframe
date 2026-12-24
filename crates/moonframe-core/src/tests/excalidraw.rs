//! The `excalidraw` component: what it hands the editor and what an agent
//! reads of it, and the board it draws where there is no editor.

use {super::*, std::collections::BTreeMap};

const WINDOW: &str = r##"local excalidraw = use "excalidraw"
    return mod { region = "main", agents = true, view = function()
        return excalidraw { id = "plan", remove = { "u1" }, elements = {
            { id = "cart", type = "rectangle", x = 0, y = 0, width = 100, height = 40, label = "Cart", backgroundColor = "#a5d8ff" },
            { id = "till", type = "ellipse", x = 200, y = 0, label = "Till" },
            { id = "pays", type = "arrow", from = "cart", to = "till", label = "pays" },
        } } end }"##;

fn open(editor: bool) -> (Workspace, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("mods/window");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("main.luau"), WINDOW).unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let ws = Workspace::open_with_capabilities(
        crate::Roots::profile(app, [], None, None, dir.path().to_owned()),
        false,
        None,
        BTreeMap::from([
            ("diagram".to_owned(), true),
            ("excalidraw".to_owned(), editor),
        ]),
    );
    (ws, dir)
}

fn look(ws: &Workspace) -> Option<String> {
    let tree = ws.view_tree("window", &|_| true, &|_, _| None).unwrap();
    let view = tree.nodes.iter().find(|node| node.role == "view");
    view.expect("a view is drawn").value.clone()
}

#[test]
fn an_agent_reads_the_outline_the_editor_sends() {
    let (mut ws, _dir) = open(true);
    assert_eq!(look(&ws), None);
    let key = "window/excalidraw#plan";
    let outline = "1 elements\ncart rectangle \"Cart\" at 9,0 size 100x40 selected";
    ws.send(key, key, Data::map([("outline", Data::from(outline))]));
    assert_eq!(look(&ws).as_deref(), Some(outline));
    assert!(ws.slot(key).unwrap().error().is_none());
}

#[test]
fn a_build_without_the_editor_draws_a_board() {
    let (ws, _dir) = open(false);
    let look = look(&ws).unwrap();
    assert!(
        look.contains(r##"cart box "Cart" at 0,0 size 100x40 fill #a5d8ff"##),
        "{look}"
    );
    assert!(
        look.contains(r#"till ellipse "Till" at 200,0 size 160x70"#),
        "{look}"
    );
    assert!(look.contains(r#"pays cart -> till "pays""#), "{look}");
}
