//! Back and forward in Simple (`simple-trail`, the plugin Back and Forward):
//! its own places, and the screens a plugin says it shows (`app:stop`).

use {
    super::{
        plugin_packages::{data, host},
        simple_plugins::sized,
        *,
    },
    crate::{Action, AppLayer, Grants, MenuEntry, Roots, SHELL},
    serde_json::{Value, json},
};

const BUTTONS: &str = "back-forward#trail";
const DESK: &str = "desk#shown";
const LIST: &str = "shell/chat-history#list";

/// An app of two kinds of screens: `{ open = note }` is the user's click, and
/// what it hears of `app/return` shows as `back to`.
const APP: &str = "return mod {
    region = 'activity',
    guarded = true,
    tab = { title = 'Desk', icon = 'book-open' },
    subscribe = { 'app/return' },
    init = function(previous) return previous or { note = 'none' } end,
    update = function(state, msg)
        if msg.topic == 'app/return' then
            state.note = if msg.value.data then msg.value.data.note else 'first'
            return state
        elseif msg.go then
            return state, { { to = 'app:go', msg = msg.go } }
        end
        state.note = msg.open
        return state, { { to = 'app:stop', msg = { title = `Note {msg.open}`, data = { note = msg.open } } } }
    end,
    view = function(state) return ui.text(`note {state.note}`) end,
}";

/// Hears all it can, to show what of a stop reaches another plugin.
const SPY: &str = "return mod {
    region = 'status',
    subscribe = { 'app/*', 'simple/*' },
    init = function(previous) return previous or { heard = '' } end,
    update = function(state, msg)
        local function dump(value)
            if type(value) ~= 'table' then return tostring(value) end
            local parts = {}
            for key, inner in value do table.insert(parts, tostring(key) .. '=' .. dump(inner)) end
            return table.concat(parts, ' ')
        end
        state.heard ..= dump(msg)
        return state
    end,
    view = function(state) return ui.text(state.heard) end,
}";

/// Another plugin's buttons, which show and ask all they can.
const BUTTONS_TOO: &str = "return mod {
    region = 'header-start',
    guarded = true,
    init = function() return {} end,
    update = function(state, msg) return state, { { to = 'app:go', msg = msg.go } } end,
    view = function(state, app, props)
        local titles = {}
        for _, stop in props and props.trail and props.trail.back or {} do table.insert(titles, stop.title) end
        return ui.text(table.concat(titles, ' '))
    end,
}";

/// With the buttons as Simple ships them: a part of it.
fn simple(buttons: bool) -> (tempfile::TempDir, Workspace) {
    simple_with(buttons, |roots, _| roots)
}

fn simple_with(
    buttons: bool,
    more: impl Fn(Roots, &Path) -> Roots,
) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("desk"), "mods/desk/main.luau", APP);
    write(&dir.path().join("spy"), "mods/spy/main.luau", SPY);
    write(
        &dir.path().join("rival"),
        "mods/rival/main.luau",
        BUTTONS_TOO,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let mut packages = vec![
        root.join("examples/projects"),
        dir.path().join("desk"),
        dir.path().join("spy"),
        dir.path().join("rival"),
    ];
    let shipped = root.join("examples/plugins/back-forward");
    if buttons {
        packages.push(shipped.clone());
    }
    let user = dir.path().join("user");
    let roots = Roots::profile(root.join("app"), packages, Some(app), None, user);
    let roots = more(roots.trusting(&shipped), &dir.path().join("rival"));
    let mut ws = Workspace::open_for_window(roots, false, None, Default::default());
    let chat = |id: &str, title: &str| {
        json!({
            "id": id, "owner": SHELL, "cwd": "/mods/window-1", "status": "live",
            "view": { "status": "idle", "title": title },
        })
    };
    let chats = [chat("a", "Lisbon"), chat("b", "Login form")];
    let history = json!({ "revision": 1, "total": 2, "unread": 0, "folders": [{ "id": "work", "name": "Work" }] });
    host(
        &mut ws,
        "chat",
        json!({ "available": true, "chats": chats, "history": history }),
    );
    sized(&mut ws, 1180, 760);
    (dir, ws)
}

/// Whether the menu bar offers Back and Forward, so their keys work.
fn offered(ws: &Workspace) -> bool {
    let items = ws.menus().iter().flat_map(|menu| &menu.items);
    let found: Vec<bool> = items
        .filter_map(|entry| match entry {
            MenuEntry::Item(item) if ["Back", "Forward"].contains(&item.label.as_str()) => {
                Some(item.available)
            },
            _ => None,
        })
        .collect();
    assert_eq!(found.len(), 2);
    found.iter().all(|on| *on)
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn send(ws: &mut Workspace, msg: Value) {
    ws.send(SHELL, SHELL, data(msg));
    fine(ws);
}

fn press(ws: &mut Workspace, from: &str, msg: Value) {
    let msg = data(msg);
    ws.dispatch_press(from, &Action::Send { to: None, msg });
    fine(ws);
}

fn chat(ws: &mut Workspace, id: &str, window: u32) {
    send(ws, json!({ "open": { "chat": id, "window": window } }));
}

fn back(ws: &mut Workspace) {
    press(ws, BUTTONS, json!({ "by": -1 }));
}

fn forward(ws: &mut Workspace) {
    press(ws, BUTTONS, json!({ "by": 1 }));
}

/// What the chat provider says next: no live chats, and this history.
fn history(ws: &mut Workspace, total: u32, folders: Value) {
    let history = json!({ "revision": 2, "total": total, "unread": 0, "folders": folders });
    let examples = json!({ "list": [{ "id": "x", "title": "X" }] });
    host(
        ws,
        "chat",
        json!({ "available": true, "chats": [], "history": history, "examples": examples }),
    );
}

/// The titles a long press lists, `way` being `back` or `forward`.
fn listed(ws: &mut Workspace, way: &str) -> Vec<String> {
    press(ws, BUTTONS, json!({ "list": way }));
    let drawn = format!("{:?}", ws.slot(BUTTONS).unwrap().view().unwrap());
    press(ws, BUTTONS, json!("close"));
    let menu = drawn.split("menu-heading").nth(1).unwrap_or_default();
    // The first text of each row is its title.
    (menu.split("\"menu-item\"").skip(1))
        .filter_map(|row| row.split("text: \"").nth(1)?.split('"').next())
        .map(str::to_owned)
        .collect()
}

fn state(ws: &Workspace, key: &str) -> Option<Data> {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    state.get(key).cloned()
}

/// The chat that shows, by its id.
fn current(ws: &Workspace) -> Option<String> {
    let n = state(ws, "current")?;
    let Some(Data::List(chats)) = state(ws, "chats") else {
        return None;
    };
    let chat = chats.iter().find(|chat| chat.get("n") == Some(&n))?;
    Some(chat.get("chat")?.as_str()?.to_owned())
}

fn note(ws: &Workspace) -> String {
    let state = ws.slot(DESK).unwrap().state().unwrap().unwrap();
    state.get("note").unwrap().as_str().unwrap().to_owned()
}

#[test]
fn it_goes_back_and_forward_through_simples_own_places() {
    let (_dir, mut ws) = simple(true);
    chat(&mut ws, "a", 1);
    chat(&mut ws, "b", 2);
    send(&mut ws, json!("home"));
    assert_eq!(listed(&mut ws, "back"), [
        "Login form",
        "Lisbon",
        "New chat"
    ]);
    back(&mut ws);
    assert_eq!(current(&ws).as_deref(), Some("b"));
    back(&mut ws);
    assert_eq!(current(&ws).as_deref(), Some("a"));
    assert_eq!(listed(&mut ws, "forward"), ["Login form", "Home"]);
    forward(&mut ws);
    assert_eq!(current(&ws).as_deref(), Some("b"));
    // Somewhere new: what was forward is gone.
    chat(&mut ws, "a", 1);
    assert!(listed(&mut ws, "forward").is_empty());
    // The menu's items and their keys do as the buttons.
    send(&mut ws, json!({ "trail": -1 }));
    assert_eq!(current(&ws).as_deref(), Some("b"));
}

#[test]
fn each_place_of_earlier_chats_is_a_stop() {
    let (_dir, mut ws) = simple(true);
    chat(&mut ws, "a", 1);
    send(&mut ws, json!("history"));
    press(&mut ws, LIST, json!({ "go": "favorites" }));
    press(&mut ws, LIST, json!({ "go": "work" }));
    // App ideas are on the Apps page, a stop of its own.
    send(&mut ws, json!({ "apps": "new" }));
    let all = ["Work", "Favorites", "Recent", "Lisbon", "New chat"];
    assert_eq!(listed(&mut ws, "back"), all);
    back(&mut ws);
    back(&mut ws);
    assert_eq!(state(&ws, "place"), Some("favorites".into()));
    assert_eq!(listed(&mut ws, "forward"), ["Work", "App ideas"]);
    // Out of the list, and into it where it was.
    chat(&mut ws, "b", 2);
    back(&mut ws);
    assert_eq!(state(&ws, "history"), Some(true.into()));
    assert_eq!(state(&ws, "place"), Some("favorites".into()));
    assert_eq!(listed(&mut ws, "back"), all[2..]);
}

#[test]
fn a_plugin_gets_back_what_it_said_of_each_screen() {
    let (_dir, mut ws) = simple(true);
    chat(&mut ws, "a", 1);
    send(&mut ws, json!({ "activity": "desk" }));
    press(&mut ws, DESK, json!({ "open": "a" }));
    press(&mut ws, DESK, json!({ "open": "b" }));
    // The same screen again is no other stop.
    press(&mut ws, DESK, json!({ "open": "b" }));
    let all = ["Note a", "Desk", "Lisbon", "New chat"];
    assert_eq!(listed(&mut ws, "back"), all);
    back(&mut ws);
    assert_eq!(note(&ws), "a");
    back(&mut ws);
    assert_eq!(note(&ws), "first");
    // Away from the app, and back into the screen it was on.
    forward(&mut ws);
    send(&mut ws, json!({ "activity": false }));
    chat(&mut ws, "b", 2);
    press(&mut ws, BUTTONS, json!({ "by": -1 }));
    press(&mut ws, BUTTONS, json!({ "by": -1 }));
    assert_eq!(state(&ws, "app"), Some("desk".into()));
    assert_eq!(note(&ws), "a");
}

#[test]
fn what_a_plugin_does_by_itself_adds_no_stop() {
    let (_dir, mut ws) = simple(true);
    send(&mut ws, json!({ "activity": "desk" }));
    press(&mut ws, DESK, json!({ "open": "a" }));
    // As from a provider's answer: it only says more of where the user is.
    ws.send(DESK, DESK, data(json!({ "open": "b" })));
    assert_eq!(listed(&mut ws, "back"), ["Desk", "New chat"]);
    // Off screen, it says nothing of where they are.
    send(&mut ws, json!({ "activity": false }));
    press(&mut ws, DESK, json!({ "open": "c" }));
    back(&mut ws);
    assert_eq!(note(&ws), "b");
}

#[test]
fn no_other_plugin_hears_of_a_stop_or_asks_to_go() {
    let (_dir, mut ws) = simple(true);
    send(&mut ws, json!({ "activity": "desk" }));
    press(&mut ws, DESK, json!({ "open": "a" }));
    press(&mut ws, DESK, json!({ "open": "b" }));
    back(&mut ws);
    let heard = format!("{:?}", ws.slot("spy").unwrap().state().unwrap());
    assert!(!heard.contains("note"), "{heard}");
    assert!(!heard.contains("Note"), "{heard}");
    let drawn = format!("{:?}", ws.slot(BUTTONS).unwrap().view().unwrap());
    assert!(!drawn.contains("note"), "{drawn}");
    let msg = data(json!({ "go": { "by": -1 } }));
    ws.dispatch_press(DESK, &Action::Send { to: None, msg });
    assert!(format!("{:?}", ws.problems()).contains("header-start"));
    assert_eq!(note(&ws), "a");
}

#[test]
fn another_plugin_s_buttons_show_only_as_the_user_allows() {
    let go = || {
        let msg = data(json!({ "go": { "by": -1 } }));
        Action::Send { to: None, msg }
    };
    let (_dir, mut ws) = simple(true);
    chat(&mut ws, "a", 1);
    chat(&mut ws, "b", 2);
    assert_eq!(ws.region("header-start"), ["back-forward"]);
    assert!(ws.slot("rival#trail").is_none());
    ws.dispatch_press("rival", &go());
    assert!(format!("{:?}", ws.problems()).contains("trail.show"));
    assert_eq!(current(&ws).as_deref(), Some("b"));

    let (_dir, mut ws) = simple_with(false, |roots, rival| {
        let trail = true;
        roots.granting(rival, Grants {
            trail,
            ..Grants::default()
        })
    });
    chat(&mut ws, "a", 1);
    chat(&mut ws, "b", 2);
    let drawn = format!("{:?}", ws.slot("rival#trail").unwrap().view().unwrap());
    assert!(drawn.contains("Lisbon"), "{drawn}");
    assert!(offered(&ws));
    ws.dispatch_press("rival#trail", &go());
    fine(&ws);
    assert_eq!(current(&ws).as_deref(), Some("a"));
}

#[test]
fn an_app_come_back_to_gets_a_key_of_its_own() {
    let key = |ws: &Workspace| {
        let panel = ws.slot("shell/app-chat#app-chat").unwrap();
        let state = panel.state().unwrap().unwrap();
        state.get("key").and_then(Data::as_str).unwrap().to_owned()
    };
    let (_dir, mut ws) = simple(true);
    send(&mut ws, json!({ "activity": "desk" }));
    send(&mut ws, json!("home"));
    let left = key(&ws);
    back(&mut ws);
    assert_eq!(state(&ws, "app"), Some("desk".into()));
    assert_ne!(key(&ws), left, "the app left still holds it");
}

#[test]
fn a_deleted_chat_is_gone_from_it() {
    let (_dir, mut ws) = simple(true);
    chat(&mut ws, "a", 1);
    chat(&mut ws, "b", 2);
    send(&mut ws, json!("home"));
    send(&mut ws, json!({ "forget": "b", "cwd": "/mods/window-2" }));
    assert_eq!(listed(&mut ws, "back"), ["Lisbon", "New chat"]);
    back(&mut ws);
    assert_eq!(current(&ws).as_deref(), Some("a"));
}

#[test]
fn a_new_chat_that_starts_is_the_same_stop() {
    let (_dir, mut ws) = simple(true);
    chat(&mut ws, "a", 1);
    send(&mut ws, json!("new"));
    let started = json!({ "started": 9, "chat": "b", "cwd": "/mods/window-2", "prompt": "Fix it" });
    send(&mut ws, started);
    assert_eq!(listed(&mut ws, "back"), ["Lisbon", "New chat"]);
}

#[test]
fn it_keeps_fifty_and_lists_ten() {
    let (_dir, mut ws) = simple(true);
    for _ in 0..40 {
        chat(&mut ws, "a", 1);
        chat(&mut ws, "b", 2);
    }
    assert_eq!(listed(&mut ws, "back").len(), 10);
    for _ in 0..60 {
        back(&mut ws);
    }
    assert!(listed(&mut ws, "back").is_empty());
    assert_eq!(listed(&mut ws, "forward").len(), 10);
}

#[test]
fn with_the_plugin_off_there_is_none() {
    let (_dir, mut ws) = simple(false);
    chat(&mut ws, "a", 1);
    send(&mut ws, json!({ "activity": "desk" }));
    press(&mut ws, DESK, json!({ "open": "a" }));
    send(&mut ws, json!({ "trail": -1 }));
    assert_eq!(state(&ws, "app"), Some("desk".into()));
    assert!(ws.slot(BUTTONS).is_none());
    assert!(!offered(&ws));
}

#[test]
fn two_alike_with_nothing_between_them_are_one() {
    let (_dir, mut ws) = simple(true);
    chat(&mut ws, "a", 1);
    chat(&mut ws, "b", 2);
    chat(&mut ws, "a", 1);
    send(&mut ws, json!({ "forget": "b", "cwd": "/mods/window-2" }));
    assert_eq!(listed(&mut ws, "back"), ["New chat"]);
    back(&mut ws);
    assert_eq!(current(&ws), None);
    assert_eq!(listed(&mut ws, "forward"), ["Lisbon"]);
}

#[test]
fn each_place_of_the_apps_page_is_a_stop() {
    let page = "shell/apps-page#apps";
    let (_dir, mut ws) = simple(true);
    chat(&mut ws, "a", 1);
    send(&mut ws, json!("apps"));
    press(&mut ws, page, json!({ "go": "improve" }));
    send(&mut ws, json!("history"));
    assert_eq!(listed(&mut ws, "back"), [
        "Improve an app",
        "Apps",
        "Lisbon",
        "New chat"
    ]);
    // Back from Earlier Chats onto the page, and within it.
    back(&mut ws);
    assert_eq!(state(&ws, "place"), Some("improve".into()));
    assert!(ws.slot(page).is_some());
    back(&mut ws);
    assert_eq!(state(&ws, "place"), Some("apps".into()));
    forward(&mut ws);
    assert_eq!(state(&ws, "place"), Some("improve".into()));
    forward(&mut ws);
    assert!(ws.slot(page).is_none() && ws.slot(LIST).is_some());
    assert_eq!(listed(&mut ws, "back")[0], "Improve an app");
}

#[test]
fn a_deleted_folder_is_gone_from_it() {
    let (_dir, mut ws) = simple(true);
    send(&mut ws, json!("history"));
    press(&mut ws, LIST, json!({ "go": "favorites" }));
    press(&mut ws, LIST, json!({ "go": "work" }));
    send(&mut ws, json!("show-saved"));
    history(&mut ws, 3, json!([]));
    assert_eq!(listed(&mut ws, "back"), ["Favorites", "Recent", "New chat"]);
    back(&mut ws);
    assert_eq!(state(&ws, "place"), Some("favorites".into()));
}

#[test]
fn earlier_chats_shows_the_usual_place_until_one_is_picked() {
    let (_dir, mut ws) = simple(true);
    history(&mut ws, 0, json!([]));
    send(&mut ws, json!("history"));
    // Examples are on the Apps page: with no chat yet, it is Recent too.
    assert_eq!(state(&ws, "listed"), Some("recent".into()));
    // The first chats arrive.
    history(&mut ws, 3, json!([]));
    press(&mut ws, LIST, json!("find"));
    assert_eq!(state(&ws, "listed"), Some("recent".into()));
    assert_eq!(state(&ws, "place"), None);
    // Picking the one it is on already goes nowhere.
    press(&mut ws, LIST, json!({ "go": "recent" }));
    assert_eq!(state(&ws, "place"), Some("recent".into()));
    assert_eq!(listed(&mut ws, "back"), ["New chat"]);
}

#[test]
fn the_list_comes_back_with_the_search_it_opened_on() {
    let query = |ws: &Workspace| {
        let state = ws.slot(LIST).unwrap().state().unwrap().unwrap();
        state
            .get("query")
            .and_then(Data::as_str)
            .unwrap()
            .to_owned()
    };
    let (_dir, mut ws) = simple(true);
    send(&mut ws, json!("history"));
    chat(&mut ws, "a", 1);
    send(&mut ws, json!({ "palette": { "search": "foo" } }));
    chat(&mut ws, "b", 2);
    back(&mut ws);
    assert_eq!(query(&ws), "foo");
    // Another place picked in it is on no search, and going back is on it again.
    press(&mut ws, LIST, json!({ "go": "favorites" }));
    assert_eq!(query(&ws), "");
    back(&mut ws);
    assert_eq!(query(&ws), "foo");
    forward(&mut ws);
    assert_eq!(query(&ws), "");
    chat(&mut ws, "b", 2);
    back(&mut ws);
    assert_eq!(state(&ws, "place"), Some("favorites".into()));
    assert_eq!(query(&ws), "");
    for _ in 0..3 {
        back(&mut ws);
    }
    assert_eq!(state(&ws, "history"), Some(true.into()));
    assert_eq!(query(&ws), "");
}

#[test]
fn it_goes_over_the_palette_and_away_from_a_problem() {
    let (_dir, mut ws) = simple(true);
    chat(&mut ws, "a", 1);
    chat(&mut ws, "b", 2);
    send(
        &mut ws,
        json!({ "action": "favorite", "ok": false, "error": "No." }),
    );
    send(&mut ws, json!("palette"));
    assert_eq!(state(&ws, "palette"), Some(true.into()));
    send(&mut ws, json!({ "trail": -1 }));
    assert_eq!(current(&ws).as_deref(), Some("a"));
    assert_eq!(state(&ws, "palette"), None);
    assert_eq!(state(&ws, "refused"), None);
}

#[test]
fn a_stop_that_was_never_drawn_has_its_title() {
    let (_dir, mut ws) = simple(true);
    ws.send_shell_together([
        data(json!({ "activity": "desk" })),
        data(json!({ "open": { "chat": "a", "window": 1 } })),
        data(json!("home")),
    ]);
    fine(&ws);
    assert_eq!(listed(&mut ws, "back"), ["Lisbon", "Desk", "New chat"]);
}

#[test]
fn an_app_opened_from_another_keeps_a_way_to_the_chats() {
    let shown = |trail: bool| {
        let bar = format!(
            "use('app-bar') {{ app = {{ id = 'desk', title = 'Desk' }}, back = {{ title = 'Hub' }}, chats_button = true, trail = {} }}",
            if trail {
                "{ mods = {}, trail = { back = {}, forward = {} } }"
            } else {
                "nil"
            }
        );
        let main =
            format!("return mod {{ region = 'status', view = function() return {bar} end }}");
        let (_dir, ws) = simple_with(true, |roots, rival| {
            write(rival, "mods/bar/main.luau", &main);
            roots
        });
        format!("{:?}", ws.slot("bar").unwrap().view().unwrap())
    };
    let (with, without) = (shown(true), shown(false));
    assert!(with.contains("Back to the chats") && !with.contains("Back to Hub"));
    assert!(without.contains("Back to Hub") && !without.contains("Back to the chats"));
}
