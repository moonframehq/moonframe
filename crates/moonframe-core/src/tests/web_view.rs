//! `ui.web_view`, through the plugin that shows one, `examples/plugins/
//! excalidraw`: what it hands its page and hears of it, what an agent reads,
//! and what it draws in a build without web views.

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
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plugin = root.join("examples/plugins/excalidraw");
    let ws = Workspace::open_with_capabilities(
        crate::Roots::profile(
            root.join("app"),
            [plugin],
            None,
            None,
            dir.path().to_owned(),
        ),
        false,
        None,
        BTreeMap::from([
            ("diagram".to_owned(), true),
            ("web-view".to_owned(), editor),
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
fn a_page_gets_the_mods_data_and_an_agent_reads_what_it_says() {
    let (mut ws, _dir) = open(true);
    assert_eq!(look(&ws), None);
    let key = "window/excalidraw#plan";
    let Some(Node::Stack(column)) = ws.slot(key).unwrap().view() else {
        panic!("a column is drawn");
    };
    let [Node::View(view)] = &column.children[..] else {
        panic!("a view fills it");
    };
    assert_eq!((view.name.as_str(), view.id.as_str()), ("web_view", "plan"));
    assert_eq!(view.props.get("folder"), Some(&Data::from("../web")));
    let elements = view.props.get("data").and_then(|data| data.get("elements"));
    assert!(matches!(elements, Some(Data::List(list)) if list.len() == 3));
    let outline = "1 elements\ncart rectangle \"Cart\" at 9,0 size 100x40 selected";
    let said = |data| Data::map([("page", Data::from("plan")), ("data", data)]);
    ws.send(
        key,
        key,
        said(Data::map([("outline", Data::from(outline))])),
    );
    assert_eq!(look(&ws).as_deref(), Some(outline));
    // A link goes to the browser, unless it is no web address.
    ws.take_requests();
    for link in ["https://acme.example", "file:///etc/passwd"] {
        ws.send(key, key, said(Data::map([("link", Data::from(link))])));
    }
    let opened = ws.take_requests();
    assert!(
        matches!(&opened[..], [(_, crate::Request::Open(url))] if url == "https://acme.example"),
        "{opened:?}"
    );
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

#[test]
fn the_plugin_keeps_a_drawing_for_each_project() {
    let (ws, _dir) = open(true);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(ws.slot("excalidraw").is_some(), "its tab is not there");
}
