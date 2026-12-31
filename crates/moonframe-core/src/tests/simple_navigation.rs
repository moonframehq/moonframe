//! What shows on the left of Simple (`apps/simple/components/simple-navigation`
//! and `simple-frame`): the user's navigation, one a plugin draws, or the one
//! that goes with the chat shown.
use {
    super::{
        simple_plugins::{shown, simple, simple_unsized, sized},
        *,
    },
    crate::{Request, Room, SHELL},
};

const RAIL: &str = "shell/app-rail#rail";
const PLUGIN: &str = "in-navigation";

/// The chat `a`, whose window is `window-7`, with `picked` everywhere.
fn chats(ws: &mut Workspace, picked: Option<&str>) {
    let chat = Data::map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-7".into()),
        ("status", "live".into()),
    ]);
    let picked = picked.map_or(Data::Nil, Into::into);
    let service = Data::map([
        ("available", true.into()),
        ("chats", Data::List(vec![chat])),
        ("interface", Data::map([("navigation", picked)])),
    ]);
    ws.set_host("chat", service);
    fine(ws);
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// The window of the chat `a`, with `props` in its tab.
fn window(dir: &tempfile::TempDir, ws: &mut Workspace, props: &str) {
    let source = format!(
        "return mod {{ tab = {{ title = 'Desk', props = {{ {props} }} }},
            view = function(_, _, props)
                return ui.text(if props and props.navigation then 'places' else 'desk')
            end }}"
    );
    write(&dir.path().join("user"), "mods/window-7/main.luau", &source);
    ws.reload();
    sized(ws, 1100, 700);
}

fn open(ws: &mut Workspace) {
    let ask = Data::map([
        ("n", Data::Integer(1)),
        ("chat", "a".into()),
        ("window", Data::Integer(7)),
    ]);
    ws.send(
        SHELL,
        SHELL,
        Data::map([("topic", "simple/open".into()), ("value", ask)]),
    );
    sized(ws, 1100, 700);
}

/// The navigation agents are told shows.
fn told(ws: &Workspace) -> String {
    let look = ws.agent_offers().remove(0).tells.unwrap();
    let navigation = look.get("navigation").expect("the navigation");
    let shown = navigation.get("shown").and_then(Data::as_str);
    shown.expect("one always shows").to_owned()
}

/// The mod the left side mounts, if one draws it.
fn mounted(ws: &Workspace) -> Option<String> {
    ["window-7", PLUGIN]
        .into_iter()
        .find(|name| ws.slot(&format!("{name}#navigation")).is_some())
        .map(str::to_owned)
}

fn has_rail(ws: &Workspace) -> bool {
    ws.slot(RAIL).is_some()
}

#[test]
fn a_plugin_s_shows_once_picked_and_the_icons_when_it_is_gone() {
    let (_dir, mut ws) = simple(&["navigation", "activity"]);
    sized(&mut ws, 1100, 700);
    chats(&mut ws, None);
    assert_eq!((mounted(&ws), has_rail(&ws)), (None, true));
    chats(&mut ws, Some(PLUGIN));
    assert_eq!((mounted(&ws), has_rail(&ws)), (Some(PLUGIN.into()), false));
    chats(&mut ws, Some("gone"));
    assert_eq!((mounted(&ws), has_rail(&ws)), (None, true));
}

#[test]
fn with_none_an_app_still_shows_and_leads_back_to_the_chats() {
    let (_dir, mut ws) = simple(&["activity"]);
    sized(&mut ws, 1100, 700);
    chats(&mut ws, Some("none"));
    assert!(!has_rail(&ws));
    ws.send(
        SHELL,
        SHELL,
        Data::map([("activity", "in-activity".into())]),
    );
    fine(&ws);
    assert!(!has_rail(&ws));
    let view = format!("{:?}", ws.slot(SHELL).unwrap().view());
    assert!(view.contains("Back to the chats"));
}

#[test]
fn a_chat_brings_its_own_only_while_it_shows_and_the_user_can_go_back() {
    let (dir, mut ws) = simple(&["activity"]);
    chats(&mut ws, None);
    window(&dir, &mut ws, "navigation = 'own', navigation_width = 9000");
    assert_eq!((mounted(&ws), has_rail(&ws)), (None, true));
    open(&mut ws);
    assert_eq!(
        (mounted(&ws), has_rail(&ws)),
        (Some("window-7".into()), false)
    );
    for (shows, rail) in [(None, true), (Some("window-7".to_owned()), false)] {
        ws.send(SHELL, SHELL, "usual-navigation".into());
        fine(&ws);
        assert_eq!((mounted(&ws), has_rail(&ws)), (shows, rail));
    }
    ws.send(SHELL, SHELL, "new".into());
    fine(&ws);
    assert_eq!((mounted(&ws), has_rail(&ws)), (None, true));
}

#[test]
fn agents_are_told_what_shows_over_the_list_of_chats() {
    let (dir, mut ws) = simple(&["activity"]);
    chats(&mut ws, None);
    window(&dir, &mut ws, "navigation = 'own'");
    open(&mut ws);
    assert_eq!(told(&ws), "window-7");
    // The list hides the chat, and with it what the chat brings.
    ws.send(SHELL, SHELL, "history".into());
    fine(&ws);
    assert_eq!((mounted(&ws), has_rail(&ws)), (None, true));
    assert_eq!(told(&ws), "icons");
}

/// A saved UI, `saved-1`, whose tab has `navigation`, shown by a click.
fn saved(dir: &tempfile::TempDir, ws: &mut Workspace, navigation: &str) {
    let saved = Data::map([("id", "saved-1".into()), ("name", "Desk".into())]);
    let service = Data::map([
        ("available", true.into()),
        ("saved", Data::List(vec![saved])),
    ]);
    ws.set_host("chat", service);
    let source = format!(
        "return mod {{ tab = {{ title = 'Desk', props = {{ navigation = '{navigation}' }} }},
            view = function() return ui.text 'desk' end }}"
    );
    for name in ["saved-1", "saved-2"] {
        let file = format!("mods/{name}/main.luau");
        write(&dir.path().join("user"), &file, &source);
    }
    ws.reload();
    sized(ws, 1100, 700);
    let go = Data::map([("saved", "saved-1".into())]);
    ws.send(SHELL, SHELL, Data::map([("go", go)]));
    fine(ws);
}

#[test]
fn a_saved_ui_brings_its_own_and_agents_are_told() {
    let (dir, mut ws) = simple(&["activity"]);
    saved(&dir, &mut ws, "none");
    assert_eq!((has_rail(&ws), told(&ws).as_str()), (false, "none"));
    ws.send(SHELL, SHELL, "usual-navigation".into());
    fine(&ws);
    assert_eq!((has_rail(&ws), told(&ws).as_str()), (true, "icons"));
}

#[test]
fn a_saved_ui_draws_its_own_but_brings_no_other() {
    let (dir, mut ws) = simple(&["activity"]);
    saved(&dir, &mut ws, "own");
    assert_eq!((has_rail(&ws), told(&ws).as_str()), (false, "saved-1"));
    assert!(ws.slot("saved-1#navigation").is_some());
    ws.send(SHELL, SHELL, "new".into());
    fine(&ws);
    assert_eq!((has_rail(&ws), told(&ws).as_str()), (true, "icons"));
    let (dir, mut ws) = simple(&["activity"]);
    saved(&dir, &mut ws, "saved-2");
    assert_eq!((has_rail(&ws), told(&ws).as_str()), (true, "icons"));
}

#[test]
fn a_chat_may_ask_for_none_but_not_for_another_chat_s() {
    let (dir, mut ws) = simple(&["activity"]);
    chats(&mut ws, None);
    window(&dir, &mut ws, "navigation = 'none'");
    open(&mut ws);
    assert!(!has_rail(&ws));
    for other in ["window-8", "shell", "in-activity"] {
        window(&dir, &mut ws, &format!("navigation = '{other}'"));
        assert_eq!((mounted(&ws), has_rail(&ws)), (None, true), "{other}");
    }
}

#[test]
fn an_agent_makes_one_the_user_s_only_by_asking() {
    let (dir, mut ws) = simple(&["activity"]);
    window(&dir, &mut ws, "navigation = 'own'");
    chats(&mut ws, None);
    let question = ws.agent_question(SHELL, "set_navigation", Some("window-7"));
    assert_eq!(
        question.unwrap().0,
        "Show the navigation “Desk” on the left in every chat?"
    );
    let (to, msg) = ws
        .agent_command(SHELL, "set_navigation", Some("window-7"), true)
        .unwrap();
    ws.take_outbox();
    ws.send(&to, &to, msg);
    assert!(format!("{:?}", ws.take_outbox()).contains("interface"));
    chats(&mut ws, Some("window-7"));
    assert_eq!(mounted(&ws).as_deref(), Some("window-7"));
}

#[test]
fn settings_offers_what_there_is() {
    let (_dir, mut ws) = simple(&["navigation"]);
    chats(&mut ws, Some(PLUGIN));
    let page = format!("{:?}", ws.slot("settings-interface").unwrap().view());
    for title in ["Icons", "None", "in-navigation"] {
        assert!(page.contains(title), "{title}: {page}");
    }
    ws.take_outbox();
    let pick = Data::map([("navigation", "none".into())]);
    ws.send("settings-interface", "settings-interface", pick);
    assert!(format!("{:?}", ws.take_outbox()).contains("interface"));
}

#[test]
fn a_plugin_s_words_reach_an_agent_cut_between_letters() {
    let (dir, mut ws) = simple(&[]);
    // Two bytes a letter, from an odd place: a cut by bytes would halve one.
    let source = format!(
        "return mod {{ region = 'navigation',
            tab = {{ title = 'Lista', props = {{ about = '{}' }} }},
            view = function() return ui.text 'here' end }}",
        "é".repeat(300)
    );
    write(&dir.path().join("user"), "mods/lista/main.luau", &source);
    ws.reload();
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("agents", Data::List(vec!["claude".into()])),
        ("cwd", "/mods".into()),
        ("chats", Data::List(vec![])),
    ]);
    ws.set_host("chat", service);
    ws.take_outbox();
    let talk = "shell/agent-chat#talk-1";
    let send = Data::map([("msg", "send".into()), ("value", "A desk".into())]);
    ws.send(talk, talk, send);
    fine(&ws);
    let start = ws.take_outbox().into_iter().find_map(|(to, _, msg)| {
        (to == "chat" && msg.get("start").is_some()).then(|| msg.get("context").cloned())
    });
    let Some(Some(Data::String(brief))) = start else {
        panic!("no brief: {start:?}")
    };
    let line = brief.lines().find(|line| line.contains("= \"lista\""));
    let words = line.expect("the plugin's line").split(": ").last().unwrap();
    assert!(
        words.starts_with("Lista. é") && words.ends_with('é'),
        "{words}"
    );
    assert_eq!(words.chars().count(), 160);
}

/// Has the window grow to what was asked for, as the app does.
fn grown(ws: &mut Workspace, from: (u32, u32)) -> (u32, u32) {
    let mut size = from;
    for (_, request) in ws.take_requests() {
        if let Request::Grow(Room::AtLeast { width, height }) = request {
            size = (size.0.max(width as u32), size.1.max(height as u32));
        }
    }
    sized(ws, size.0, size.1);
    size
}

/// A chat is as wide beside a navigation as with none, each time it grows out
/// of the launcher, so what a plugin shows on its right has its room.
#[test]
fn a_chat_has_its_room_beside_whatever_shows_on_the_left() {
    const LAUNCHER: (u32, u32) = (680, 184);
    for (picked, left) in [(None, 48), (Some("none"), 0), (Some(PLUGIN), 240)] {
        let (_dir, mut ws) = simple_unsized(&["navigation", "right"], &[], None);
        // The launcher keeps its size: nothing asks for more as it opens.
        assert_eq!(grown(&mut ws, LAUNCHER), LAUNCHER, "{picked:?}");
        chats(&mut ws, picked);
        for round in 0..3 {
            assert!(!has_rail(&ws) && mounted(&ws).is_none(), "{picked:?}");
            assert_eq!(grown(&mut ws, LAUNCHER), LAUNCHER, "{picked:?} {round}");
            ws.send(SHELL, SHELL, "room".into());
            let size = grown(&mut ws, LAUNCHER);
            assert_eq!(size, (680 + left, 480), "{picked:?} {round}");
            assert_eq!(shown(&ws), ["right"], "{picked:?} {round}");
            // What shows then asks for no more.
            assert_eq!(grown(&mut ws, size), size, "{picked:?} {round}");
            sized(&mut ws, LAUNCHER.0, LAUNCHER.1);
            ws.take_requests();
        }
    }
}

/// The window eases there, and is drawn on its way.
#[test]
fn a_window_on_its_way_out_of_the_launcher_grows_no_further() {
    let (_dir, mut ws) = simple_unsized(&["right"], &[], None);
    sized(&mut ws, 680, 184);
    ws.send(SHELL, SHELL, "room".into());
    ws.take_requests();
    for size in [(696, 310), (704, 340), (728, 480)] {
        sized(&mut ws, size.0, size.1);
        assert!(has_rail(&ws));
        assert_eq!(grown(&mut ws, size), size);
    }
}

/// A window from before the bar, as wide as a chat was, keeps what it shows.
#[test]
fn a_window_from_before_the_bar_grows_by_it_once() {
    let (_dir, mut ws) = simple(&["right"]);
    // Nothing was asked: the window was that large already.
    assert_eq!(grown(&mut ws, (680, 480)), (728, 480));
    assert_eq!(shown(&ws), ["right"]);
    assert_eq!(grown(&mut ws, (728, 480)), (728, 480));
}

#[test]
fn the_chat_s_title_leaves_the_sidebar_its_room() {
    let (_dir, mut ws) = simple(&["sidebar"]);
    let widest = |ws: &Workspace| {
        let title = ws.slot("shell/ui-bookmark#versions-1").expect("the title");
        let view = format!("{:?}", title.view());
        let (_, rest) = view.split_once("max_width: Some(").expect("a limit");
        rest.split_once(')').unwrap().0.to_owned()
    };
    // With the icons, the bar is as wide as the window.
    chats(&mut ws, None);
    open(&mut ws);
    sized(&mut ws, 900, 700);
    assert_eq!(widest(&ws), "360.0");
    // With none, it is beside the sidebar.
    chats(&mut ws, Some("none"));
    assert_eq!(widest(&ws), "120.0");
    ws.send(SHELL, SHELL, Data::map([("sidebar", false.into())]));
    fine(&ws);
    assert_eq!(widest(&ws), "360.0");
}
