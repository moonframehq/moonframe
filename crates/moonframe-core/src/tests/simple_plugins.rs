//! Where a plugin shows in Simple (`apps/simple`): the panel on the right
//! and the status line under the chat, by the starter app's region names. The
//! panel's tabs are in `simple_tabs`.
use {
    super::*,
    crate::{AppLayer, Request, Room, Roots, SHELL, WindowState},
};

/// Simple with a plugin of one mod for each of `regions`.
pub(super) fn simple(regions: &[&str]) -> (tempfile::TempDir, Workspace) {
    simple_with(regions, &[])
}

/// Simple in a build with the features `built`.
pub(super) fn simple_with(regions: &[&str], built: &[&str]) -> (tempfile::TempDir, Workspace) {
    simple_kept(regions, built, None)
}

/// Simple with its state kept in `store`, as across launches.
pub(super) fn simple_kept(
    regions: &[&str],
    built: &[&str],
    store: Option<Box<dyn crate::Persist>>,
) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple_unsized(regions, built, store);
    sized(&mut ws, 680, 480);
    (dir, ws)
}

/// Simple as it is loaded, before the app says how large its window is.
pub(super) fn simple_unsized(
    regions: &[&str],
    built: &[&str],
    store: Option<Box<dyn crate::Persist>>,
) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let plugin = dir.path().join("plugin");
    for region in regions {
        write(
            &plugin,
            &format!("mods/in-{region}/main.luau"),
            &format!(
                "return mod {{ region = '{region}', view = function() return ui.text 'here' end }}"
            ),
        );
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects"), plugin],
        Some(app),
        None,
        dir.path().join("user"),
    );
    let built = built
        .iter()
        .map(|name| ((*name).to_owned(), true))
        .collect();
    let mut ws = Workspace::open_with_capabilities(roots, false, store, built);
    ws.take_outbox();
    (dir, ws)
}

pub(super) fn sized(ws: &mut Workspace, width: u32, height: u32) {
    ws.set_window(WindowState {
        size: Some((width, height)),
        ..WindowState::default()
    });
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// The regions the shell shows, in order.
pub(super) fn shown(ws: &Workspace) -> Vec<String> {
    fn walk(node: &Node, out: &mut Vec<String>) {
        match node {
            Node::Region(region) => out.push(region.name.to_string()),
            Node::Instance(instance) if instance.id == "side" => out.push("right".to_owned()),
            Node::Instance(instance) if instance.id == "status" => out.push("status".to_owned()),
            Node::Stack(stack) => stack.children.iter().for_each(|child| walk(child, out)),
            Node::Split(split) => (split.panes.iter())
                .filter(|pane| pane.visible)
                .flat_map(|pane| &pane.children)
                .for_each(|child| walk(child, out)),
            _ => {},
        }
    }
    let mut out = Vec::new();
    walk(ws.slot(SHELL).unwrap().view().unwrap(), &mut out);
    out
}

fn panel(ws: &mut Workspace, shows: bool, width: i64) {
    let msg = Data::map([("panel", shows.into()), ("width", Data::Integer(width))]);
    ws.send(SHELL, SHELL, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn without_a_plugin_nothing_is_added() {
    let (_dir, ws) = simple(&[]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(shown(&ws), Vec::<String>::new());
}

#[test]
fn a_plugin_shows_in_the_place_it_names() {
    // Either end brings the line, which has room for both.
    for region in ["status", "status-right"] {
        let (_dir, ws) = simple(&[region]);
        assert_eq!(shown(&ws), ["status"]);
    }
    let (_dir, mut ws) = simple(&["right"]);
    // The chat, the panel and the activity bar.
    sized(&mut ws, 728, 480);
    assert_eq!(shown(&ws), ["right"]);
    panel(&mut ws, false, 0);
    assert_eq!(shown(&ws), Vec::<String>::new());
}

#[test]
fn a_launcher_shows_none_and_its_button_makes_room() {
    let (_dir, mut ws) = simple(&["right", "status"]);
    sized(&mut ws, 680, 184);
    assert_eq!(shown(&ws), Vec::<String>::new());
    let view = format!("{:?}", ws.slot(SHELL).unwrap().view());
    assert!(view.contains("Show the panel"), "{view}");
    // What it asked as it opened.
    ws.take_requests();
    panel(&mut ws, true, 960);
    let asked = ws.take_requests();
    // And the activity bar's.
    assert!(
        matches!(asked[..], [(
            _,
            Request::Grow(Room::AtLeast {
                width: 1008.0,
                height: 480.0
            })
        )]),
        "{asked:?}"
    );
    sized(&mut ws, 1008, 480);
    assert_eq!(shown(&ws), ["right", "status"]);
    // Closing Earlier Chats leaves the panel its room.
    ws.send(SHELL, SHELL, "history".into());
    ws.send(SHELL, SHELL, "history".into());
    let asked = ws.take_requests();
    let back = |(_, request): &(_, Request)| matches!(request, Request::Grow(Room::Back));
    assert!(!asked.iter().any(back), "{asked:?}");
}

#[test]
fn a_panel_never_squeezes_the_chat_out() {
    let (_dir, mut ws) = simple(&["sidebar", "right"]);
    // Room for the chat and one of them: the sidebar goes first.
    assert_eq!(shown(&ws), ["sidebar"]);
    sized(&mut ws, 1008, 480);
    assert_eq!(shown(&ws), ["sidebar", "right"]);
}

#[test]
fn a_chat_s_window_asks_for_room_beside_the_panel() {
    let (dir, mut ws) = simple(&["right", "status"]);
    let window = "return mod { tab = {}, view = function() return ui.text 'map' end }";
    write(&dir.path().join("user"), "mods/window-7/main.luau", window);
    ws.reload();
    let started = Data::map([
        ("started", Data::Integer(1)),
        ("chat", "a".into()),
        ("cwd", "/mods/window-7".into()),
        ("prompt", "a map".into()),
    ]);
    ws.send(SHELL, SHELL, started);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let asked: Vec<_> = (ws.take_requests().into_iter())
        .map(|(_, request)| request)
        .collect();
    // The room a window gets alone, and what the bar and the plugins take.
    let whole = |request: &Request| {
        matches!(
            request,
            Request::Grow(Room::AtLeast {
                width: 1548.0,
                height: 788.0
            })
        )
    };
    assert!(asked.iter().any(whole), "{asked:?}");
    sized(&mut ws, 1548, 788);
    assert_eq!(shown(&ws), ["right", "status"]);
}

const LINE: &str = "shell/status-line#status";

/// The mods on the status line, in order.
fn widgets(ws: &Workspace) -> Vec<String> {
    let mut found = Vec::new();
    ws.slot(LINE).unwrap().view().unwrap().mounts(&mut |node| {
        if let Node::Mount(name) = node {
            found.push(name.to_string());
        }
    });
    found
}

/// Drops the mod `carried` on `target`, `x` across it.
fn drop_widget(ws: &mut Workspace, carried: &str, target: &str, x: f64) {
    let msg = Data::map([
        ("widget_drop", target.into()),
        ("phase", "drop".into()),
        ("carry", Data::map([("widget", carried.into())])),
        ("x", Data::Number(x)),
    ]);
    ws.send(LINE, LINE, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn widgets_stay_where_the_user_drags_them() {
    let (dir, mut ws) = simple(&["status", "status-right"]);
    let more = |name: &str| {
        let source =
            "return mod { region = 'status', view = function() return ui.text 'more' end }";
        write(
            &dir.path().join("plugin"),
            &format!("mods/{name}/main.luau"),
            source,
        );
    };
    more("more");
    ws.reload();
    assert_eq!(widgets(&ws), ["in-status", "more", "in-status-right"]);
    drop_widget(&mut ws, "more", "in-status", 0.2);
    assert_eq!(widgets(&ws), ["more", "in-status", "in-status-right"]);
    // To the other end, and one added later joins the end it asks for.
    drop_widget(&mut ws, "more", "in-status-right", 0.8);
    assert_eq!(widgets(&ws), ["in-status", "in-status-right", "more"]);
    more("newer");
    ws.reload();
    assert_eq!(widgets(&ws), [
        "in-status",
        "newer",
        "in-status-right",
        "more"
    ]);
    // The space between: each half is the end nearer to it.
    drop_widget(&mut ws, "in-status", "/", 0.9);
    drop_widget(&mut ws, "more", "/", 0.1);
    assert_eq!(widgets(&ws), [
        "newer",
        "more",
        "in-status",
        "in-status-right"
    ]);
    // What isn't a widget here changes nothing.
    drop_widget(&mut ws, "shell", "more", 0.1);
    assert_eq!(widgets(&ws).len(), 4);
}
