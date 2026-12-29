//! The page a plugin shows beside a chat in Simple, in the region `stage`
//! (`apps/simple/components/plugin-stage.luau`).
use {
    super::{
        simple_plugins::{shown, simple},
        *,
    },
    crate::{Request, Room, SHELL},
};

fn staged(ws: &mut Workspace, windows: &[&str]) {
    let windows = windows.iter().map(|window| (*window).into()).collect();
    let told = Data::map([("windows", Data::List(windows))]);
    ws.send("in-stage", "topic:simple/stage", told);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn start(ws: &mut Workspace) {
    let started = Data::map([
        ("started", Data::Integer(1)),
        ("chat", "a".into()),
        ("cwd", "/mods/window-7".into()),
        ("prompt", "a page".into()),
    ]);
    ws.send(SHELL, SHELL, started);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_plugin_s_page_shows_beside_the_chats_it_names() {
    let (_dir, mut ws) = simple(&["stage"]);
    staged(&mut ws, &["window-7"]);
    // A new chat has no window yet.
    assert_eq!(shown(&ws), Vec::<String>::new());
    start(&mut ws);
    assert_eq!(shown(&ws), ["stage"]);
    // The app's window grows for it, as for a chat's own.
    let grows = |(_, request): &(_, Request)| {
        matches!(
            request,
            Request::Grow(Room::AtLeast {
                width: 1180.0,
                height: 760.0
            })
        )
    };
    assert!(ws.take_requests().iter().any(grows));
    ws.send(SHELL, SHELL, "history".into());
    assert_eq!(shown(&ws), Vec::<String>::new());
    ws.send(SHELL, SHELL, "history".into());
    assert_eq!(shown(&ws), ["stage"]);
    staged(&mut ws, &["window-8"]);
    assert_eq!(shown(&ws), Vec::<String>::new());
}

/// Any mod can say it on the topic: without a plugin there, nothing changes.
#[test]
fn without_a_plugin_there_is_no_place_for_a_page() {
    let (_dir, mut ws) = simple(&["right"]);
    start(&mut ws);
    let before = shown(&ws);
    staged(&mut ws, &["window-7"]);
    assert_eq!(shown(&ws), before);
}
