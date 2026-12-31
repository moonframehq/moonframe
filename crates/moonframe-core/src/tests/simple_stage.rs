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
                width: 1228.0,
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

#[test]
fn another_region_cannot_show_or_hide_the_stage_or_redirect_the_chat() {
    for open in [false, true] {
        let (_dir, mut ws) = simple(&["stage", "right"]);
        start(&mut ws);
        let windows = if open {
            vec!["window-7"]
        } else {
            vec![]
        };
        staged(&mut ws, &windows);
        let before = shown(&ws);
        let kept = ws.topic("simple/stage").cloned();
        let forged = if open {
            vec![]
        } else {
            vec!["window-7".into()]
        };
        ws.send(
            "in-right",
            "topic:simple/stage",
            Data::map([("by", "in-stage".into()), ("windows", Data::List(forged))]),
        );
        assert_eq!(ws.topic("simple/stage"), kept.as_ref());
        assert_eq!(shown(&ws), before);
        assert!(ws.slot("in-right").unwrap().error().is_some());
    }
    let (_dir, mut ws) = simple(&["right"]);
    start(&mut ws);
    let chat = ws.topic("simple/chats").cloned();
    ws.send(
        "in-right",
        "topic:simple/chats",
        Data::map([("window", "window-8".into())]),
    );
    assert_eq!(ws.topic("simple/chats"), chat.as_ref());
}

#[test]
fn each_stage_mod_can_only_clear_its_own_windows() {
    let (dir, mut ws) = simple(&["stage"]);
    write(
        &dir.path().join("plugin"),
        "mods/browser/main.luau",
        "return mod { region = 'stage', view = function() return ui.text 'browser' end }",
    );
    ws.reload();
    start(&mut ws);
    ws.send(
        "in-stage",
        "topic:simple/stage",
        Data::map([
            ("by", "browser".into()),
            ("windows", Data::List(vec!["window-7".into()])),
        ]),
    );
    assert_eq!(
        ws.topic("simple/stage").unwrap().get("by"),
        Some(&"in-stage".into())
    );
    assert_eq!(shown(&ws), ["stage"]);
    ws.send(
        "browser",
        "topic:simple/stage",
        Data::map([("windows", Data::List(vec![]))]),
    );
    assert_eq!(shown(&ws), ["stage"]);
    staged(&mut ws, &[]);
    assert!(shown(&ws).is_empty());
}

#[test]
fn another_package_cannot_toggle_the_browser_even_through_its_button() {
    let (_dir, mut ws) = plugin_packages::simple("browser");
    start(&mut ws);
    let toggle = Data::map([("toggle", true.into())]);
    for target in ["browser", "browser-button"] {
        ws.send(SHELL, target, toggle.clone());
        assert!(!shown(&ws).iter().any(|region| region == "stage"));
        assert!(ws.slot(SHELL).unwrap().error().is_some());
    }
}

#[test]
fn windowless_chats_do_not_share_a_page() {
    let (_dir, mut ws) = simple(&["stage"]);
    let open = |ws: &mut Workspace, id: &str| {
        ws.send(
            SHELL,
            SHELL,
            Data::map([
                ("action", "start".into()),
                ("ok", true.into()),
                ("chat", id.into()),
            ]),
        );
        ws.topic("simple/chats")
            .unwrap()
            .get("window")
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    };
    let first = open(&mut ws, "one");
    assert_ne!(first, "window-0");
    staged(&mut ws, &[&first]);
    assert_eq!(shown(&ws), ["stage"]);
    assert_ne!(open(&mut ws, "two"), first);
    assert!(shown(&ws).is_empty());
    assert_eq!(open(&mut ws, "one"), first);
    assert_eq!(shown(&ws), ["stage"]);
}
