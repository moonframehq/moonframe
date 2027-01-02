//! Exercise `ui.web_view` through Excalidraw and Shift, including page data,
//! messages, agent visibility and fallback rendering.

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

/// PluginTest exposes fallback text. Inspect the web payload for the selected
/// station’s excerpt and follow-up eligibility.
#[test]
fn shift_only_shows_live_tools_and_honors_terminal_sessions() {
    use {
        crate::{
            AppLayer, Grants, Roots,
            tests::plugin_packages::{host, tell},
        },
        serde_json::json,
    };

    let dir = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plugin = root.join("examples/plugins/shift");
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects"), plugin.clone()],
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        dir.path().join("user"),
    )
    .granting(&plugin, Grants {
        read_chats: true,
        ..Grants::default()
    });
    let mut ws = Workspace::open_with_capabilities(
        roots,
        false,
        None,
        BTreeMap::from([("web-view".to_owned(), true)]),
    );
    let floor = "shift#shown";
    tell(&mut ws, "shell", "shell", json!({"activity": "shift"}));
    for (phase, live, reason, answer, send) in [
        ("live", true, "", "Running", true),
        ("live", false, "", "Answer", true),
        ("ended", true, "", "Answer", false),
        ("failed", true, "", "Answer", false),
        (
            "ended",
            true,
            "the chat ended while the app was closed",
            "Answer",
            true,
        ),
    ] {
        host(
            &mut ws,
            "chat",
            json!({"available": true, "chats": [{
                "owner": "shell", "cwd": "/project", "id": "a", "status": phase,
                "unread": true, "error": reason,
                "view": {"status": "working", "rows": [
                    {"type": "answer", "text": "Answer"},
                    {"type": "tools", "status": "running", "live": live, "current": "Running"}
                ]}
            }]}),
        );
        tell(
            &mut ws,
            floor,
            floor,
            json!({"page":"floor", "data":{"action":"select", "id":"a"}}),
        );
        let Some(Node::View(view)) = ws.slot(floor).unwrap().view() else {
            panic!("missing Shift web view");
        };
        let Some(Data::List(desks)) = view.props.get("data").and_then(|data| data.get("desks"))
        else {
            panic!("missing Shift stations");
        };
        assert_eq!(
            desks[0].get("answer"),
            Some(&Data::from(answer)),
            "{phase}, live={live}"
        );
        assert_eq!(
            desks[0].get("canSend"),
            Some(&Data::Bool(send)),
            "{phase}, {reason}"
        );
    }
}
