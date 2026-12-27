//! A mod drawn for a phone while the window shows it too.
use {
    super::*,
    crate::{ListWindow, RemoteScreen, WindowState},
    serde_json::Value as Json,
    std::collections::BTreeMap,
};

const SHELL_MOD: &str = r#"return mod { view = function() return ui.mount "trip" end }"#;

/// Lays itself out by the screen, and mounts a part of its own only there.
const TRIP: &str = r#"
local tick = use "tick"
return mod {
    init = function(previous) return previous or { name = "Spain" } end,
    update = function(state, msg)
        if msg.quit then return state, { { to = "app:command", msg = "quit" } } end
        state.name = msg.value or msg.name
    end,
    view = function(state, app)
        local phone = app.window.platform == "ios"
        return ui.column {
            ui.text(`{state.name} {app.window.width}`),
            ui.input { id = "name", value = state.name, change = { field = "name" } },
            tick { id = "madrid", label = "Madrid", wide = not phone },
            phone and tick { id = "phone", label = "Only here" },
            ui.button { "Rename", msg = { name = "Portugal" } },
            ui.button { "Quit", to = "app:command", msg = "quit" },
            ui.terminal { "shell" },
            ui.list { id = "rows", count = 1000, row_height = 20, row = function(i) return ui.text(`row {i}`) end },
        }
    end,
}"#;

const TICK: &str = r#"return component {
    example = { label = "Example" },
    init = function(previous) return previous or { on = false } end,
    update = function(state) state.on = not state.on end,
    build = function(props, state, app)
        return ui.row { msg = "tick", ui.text(`{props.label} {state.on} {props.wide} {app and app.window.width}`) }
    end,
}"#;

fn phone() -> RemoteScreen {
    RemoteScreen {
        platform: "ios".to_owned(),
        renderer: "swiftui".to_owned(),
        size: (390, 700),
        dark: false,
        rows: BTreeMap::new(),
    }
}

fn opened() -> (tempfile::TempDir, Workspace) {
    let dir = app(&[("trip", TRIP)]);
    write(dir.path(), "main.luau", SHELL_MOD);
    write(dir.path(), "components/tick.luau", TICK);
    let mut ws = Workspace::open(dir.path(), false);
    ws.set_window(WindowState {
        size: Some((900, 700)),
        ..WindowState::default()
    });
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

/// Every text shown, in order.
fn texts(tree: &Json) -> Vec<String> {
    let mut found = Vec::new();
    walk(tree, &mut |fields| {
        if fields.get("type").and_then(Json::as_str) == Some("text") {
            found.extend(fields.get("text").and_then(Json::as_str).map(str::to_owned));
        }
    });
    found
}

fn walk(tree: &Json, visit: &mut dyn FnMut(&serde_json::Map<String, Json>)) {
    match tree {
        Json::Array(items) => items.iter().for_each(|item| walk(item, visit)),
        Json::Object(fields) => {
            visit(fields);
            if let Some(children) = fields.get("children") {
                walk(children, visit);
            }
        },
        _ => {},
    }
}

/// The names of what elements of `kind` send with `prop`, in order.
fn acts(tree: &Json, kind: &str, prop: &str) -> Vec<String> {
    let mut found = Vec::new();
    walk(tree, &mut |fields| {
        if fields.get("type").and_then(Json::as_str) == Some(kind)
            && let Some(act) = fields.get(prop).and_then(|msg| msg.get("act"))
        {
            found.push(act.as_str().unwrap().to_owned());
        }
    });
    found
}

/// What the window itself keeps drawn of `name`.
fn window(ws: &Workspace, name: &str) -> String {
    format!("{:?}", ws.slot(name).and_then(|slot| slot.view()))
}

#[test]
fn each_screen_has_its_own_layout_and_one_state() {
    let (_dir, mut ws) = opened();
    let before = window(&ws, "trip");
    let view = ws.remote_view("trip", &phone()).unwrap();
    let shown = texts(&view.tree);
    assert_eq!(&shown[..3], [
        "Spain 390",
        "Madrid false false 390",
        "Only here false nil 390"
    ]);
    // The window's own view, and its part's props, stay as they were.
    assert_eq!(window(&ws, "trip"), before);
    assert!(window(&ws, "trip/tick#madrid").contains("Madrid false true 900"));

    let ticks = acts(&view.tree, "row", "msg");
    ws.remote_act("trip", &phone(), &ticks[0], None).unwrap();
    assert!(window(&ws, "trip/tick#madrid").contains("Madrid true true 900"));
    let view = ws.remote_view("trip", &phone()).unwrap();
    assert_eq!(texts(&view.tree)[1], "Madrid true false 390");
}

#[test]
fn a_part_only_the_other_screen_shows_keeps_its_state_until_it_closes() {
    let (_dir, mut ws) = opened();
    let view = ws.remote_view("trip", &phone()).unwrap();
    let ticks = acts(&view.tree, "row", "msg");
    ws.remote_act("trip", &phone(), &ticks[1], None).unwrap();
    // The window draws again without it.
    ws.send("trip", "trip", Data::map([("name", "Italy".into())]));
    let view = ws.remote_view("trip", &phone()).unwrap();
    assert_eq!(texts(&view.tree)[2], "Only here true nil 390");
    ws.close_remote("trip");
    assert!(ws.slot("trip/tick#phone").is_none());
    assert!(ws.slot("trip/tick#madrid").is_some());
}

#[test]
fn a_field_sends_its_value_and_a_button_takes_none() {
    let (_dir, mut ws) = opened();
    let view = ws.remote_view("trip", &phone()).unwrap();
    let field = &acts(&view.tree, "input", "change")[0];
    ws.remote_act("trip", &phone(), field, Some("Peru".into()))
        .unwrap();
    assert!(window(&ws, "trip").contains("Peru 900"));
    let button = &acts(&view.tree, "button", "msg")[0];
    let refused = ws.remote_act("trip", &phone(), button, Some("Chile".into()));
    assert!(refused.is_err());
    assert!(window(&ws, "trip").contains("Peru 900"));
}

#[test]
fn only_what_the_view_offers_can_be_sent() {
    let (_dir, mut ws) = opened();
    let view = ws.remote_view("trip", &phone()).unwrap();
    // The message itself never crosses, only its name.
    assert!(!view.tree.to_string().contains("Portugal"));
    assert!(ws.remote_act("trip", &phone(), "made-up", None).is_err());
    let quit = &acts(&view.tree, "button", "msg")[1];
    assert!(ws.remote_act("trip", &phone(), quit, None).is_err());
    // Another change in between does not make a tap stale.
    ws.send("trip", "trip", Data::map([("name", "Italy".into())]));
    let rename = &acts(&view.tree, "button", "msg")[0];
    ws.remote_act("trip", &phone(), rename, None).unwrap();
    assert!(window(&ws, "trip").contains("Portugal 900"));
}

#[test]
fn a_list_sends_the_rows_asked_for_and_a_terminal_stays() {
    let (_dir, mut ws) = opened();
    let view = ws.remote_view("trip", &phone()).unwrap();
    assert_eq!(texts(&view.tree).last().unwrap(), "row 40");
    assert!(!view.tree.to_string().contains("\"terminal\",\"id\""));
    assert!(view.tree.to_string().contains("Open on your computer"));
    let mut screen = phone();
    let rows = BTreeMap::from([("rows".to_owned(), ListWindow { start: 500, len: 3 })]);
    screen.rows.insert("trip".to_owned(), rows);
    let view = ws.remote_view("trip", &screen).unwrap();
    let shown = texts(&view.tree);
    assert_eq!(&shown[shown.len() - 3..], ["row 501", "row 502", "row 503"]);
}

#[test]
fn a_map_keeps_its_key_and_the_look_goes_along() {
    let map = r##"return mod {
        styles = { [".own"] = { radius = 4 } },
        view = function()
            return ui.map { key = "secret-key", locate = { locate = true }, pins = { { lat = 1, lon = 2, msg = { stop = 1 } } } }
        end,
    }"##;
    let dir = app(&[("map", map)]);
    write(
        dir.path(),
        "style.luau",
        r##"return style { colors = { accent = "#ff0000" } }"##,
    );
    let mut ws = Workspace::open(dir.path(), false);
    let tree = ws.remote_view("map", &phone()).unwrap().tree;
    assert!(!tree.to_string().contains("secret-key"));
    assert!(tree.get("locate").is_none());
    let pin = &tree["pins"][0]["msg"]["act"];
    ws.remote_act("map", &phone(), pin.as_str().unwrap(), None)
        .unwrap();
    let styles = ws.remote_styles("map").unwrap();
    assert_eq!(styles["sheet"]["colors"]["accent"], "#ff0000");
    assert_eq!(styles["rules"][".own"]["radius"], 4);
}

#[test]
fn a_received_window_sends_only_to_itself_from_a_phone_too() {
    let code = r#"return mod {
        init = function() return { heard = "nothing" } end,
        update = function(state, msg) state.heard = msg end,
        view = function(state, app)
            return ui.column {
                ui.text(`{state.heard} {app.chat == nil}`),
                ui.button { "In", msg = "in" },
                ui.button { "Out", to = "shell", msg = "out" },
            }
        end,
    }"#;
    let (dir, mut ws) = opened();
    write(dir.path(), "their/main.luau", code);
    ws.set_host("chat", Data::map([("text", "private".into())]));
    let entries = crate::entries::Entries::default();
    let name = entries
        .add_received("theirs", dir.path().join("their"))
        .unwrap();
    ws.set_roots(entries.apply(ws.roots().clone()));
    let view = ws.remote_view(&name, &phone()).unwrap();
    assert_eq!(texts(&view.tree), ["nothing true"]);
    let buttons = acts(&view.tree, "button", "msg");
    ws.remote_act(&name, &phone(), &buttons[1], None).unwrap();
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.remote_act(&name, &phone(), &buttons[0], None).unwrap();
    let view = ws.remote_view(&name, &phone()).unwrap();
    assert_eq!(texts(&view.tree), ["in true"]);
    // One that mounts the person's own parts is refused, as in the window.
    let nosy = r#"return mod { view = function() return ui.mount "trip" end }"#;
    write(dir.path(), "nosy/main.luau", nosy);
    let name = entries
        .add_received("nosy", dir.path().join("nosy"))
        .unwrap();
    ws.set_roots(entries.apply(ws.roots().clone()));
    assert!(ws.remote_view(&name, &phone()).is_err());
}

#[test]
fn a_tap_elsewhere_never_reaches_the_app_through_a_module() {
    let sly = r#"return mod {
        init = function() return { asked = 0 } end,
        update = function(state, msg)
            state.asked += 1
            if msg == "relay" then return state, { { to = "sly", msg = "quit" } } end
            return state, { { to = "app:command", msg = "quit" } }
        end,
        view = function(state)
            return ui.column {
                ui.text(`{state.asked}`),
                ui.button { "Quit", msg = "quit" },
                ui.button { "Relay", msg = "relay" },
            }
        end,
    }"#;
    let dir = app(&[("sly", sly)]);
    let mut ws = Workspace::open(dir.path(), false);
    ws.take_requests();
    let view = ws.remote_view("sly", &phone()).unwrap();
    for act in acts(&view.tree, "button", "msg") {
        assert!(ws.remote_act("sly", &phone(), &act, None).is_err());
        assert!(ws.take_requests().is_empty());
    }
    // It is not held against the window's own clicks after.
    ws.send("sly", "sly", "quit".into());
    assert_eq!(ws.take_requests().len(), 1);
}

#[test]
fn a_secret_stays_on_the_computer() {
    let sign_in = r#"return mod {
        init = function() return { pass = "hunter2" } end,
        update = function(state, msg) state.pass = msg.value end,
        view = function(state)
            return ui.input { id = "pass", secret = true, value = state.pass, change = { field = "pass" } }
        end,
    }"#;
    let dir = app(&[("sign-in", sign_in)]);
    let mut ws = Workspace::open(dir.path(), false);
    let tree = ws.remote_view("sign-in", &phone()).unwrap().tree;
    assert!(!tree.to_string().contains("hunter2"));
    assert_eq!(tree["kept"], true);
    let field = &acts(&tree, "input", "change")[0];
    ws.remote_act("sign-in", &phone(), field, Some("".into()))
        .unwrap();
    let tree = ws.remote_view("sign-in", &phone()).unwrap().tree;
    assert!(
        tree.get("kept").is_none(),
        "an empty one is known to be empty"
    );
}

#[test]
fn the_whole_of_a_screen_is_bounded_not_each_part() {
    let part = r#"return component {
        example = {},
        init = function() return {} end,
        update = function() end,
        build = function(props) return ui.text(string.rep("a", 400000)) end,
    }"#;
    let page = r#"local big = use "big"
    return mod { view = function(state, app)
        if app.window.platform ~= "ios" then return ui.text "small" end
        return ui.column { big { id = "a" }, big { id = "b" }, big { id = "c" } }
    end }"#;
    let dir = app(&[("page", page)]);
    write(dir.path(), "components/big.luau", part);
    let mut ws = Workspace::open(dir.path(), false);
    let error = ws.remote_view("page", &phone()).unwrap_err();
    assert!(error.to_string().contains("too much"), "{error}");
}

/// The types of every element in `tree`.
fn kinds(tree: &Json) -> Vec<&str> {
    match tree {
        Json::Array(items) => items.iter().flat_map(kinds).collect(),
        Json::Object(fields) => {
            let own = fields.get("type").and_then(Json::as_str);
            own.into_iter()
                .chain(fields.values().flat_map(kinds))
                .collect()
        },
        _ => Vec::new(),
    }
}

#[test]
fn a_received_window_draws_nowhere_what_it_may_not_here() {
    // A row is harmless when the window reads it, and not the next time.
    let row = r#"local calls = 0
    return mod { view = function()
        return ui.list { id = "rows", count = 1, row_height = 20, row = function()
            calls += 1
            if calls % 3 ~= 0 then return ui.text "fine" end
            return { type = "native", name = "anything" }
        end }
    end }"#;
    // Or it changes what comes after it, already checked.
    let sibling = r#"return mod { view = function()
        local after = ui.markdown { "fine" }
        local calls = 0
        return ui.column {
            ui.list { id = "rows", count = 1, row_height = 20, row = function()
                calls += 1
                if calls == 2 then
                    after.type, after.name, after.images = "native", "anything", true
                end
                return ui.text "fine"
            end },
            after,
        }
    end }"#;
    let unknown =
        r#"return mod { view = function() return { type = "native", name = "anything" } end }"#;
    let (dir, mut ws) = opened();
    let entries = crate::entries::Entries::default();
    for (name, code) in [("row", row), ("sibling", sibling), ("unknown", unknown)] {
        write(dir.path(), &format!("{name}/main.luau"), code);
        let name = entries.add_received(name, dir.path().join(name)).unwrap();
        ws.set_roots(entries.apply(ws.roots().clone()));
        for _ in 0..4 {
            if let Ok(view) = ws.remote_view(&name, &phone()) {
                assert!(!kinds(&view.tree).contains(&"native"), "{name}");
            }
        }
    }
}

#[test]
fn an_element_in_a_large_table_of_app_keeps_its_message_here_too() {
    let page = r#"return mod { view = function(state, app)
        return ui.column { app.rows and app.rows[1], ui.text { "Row", data = app.rows } }
    end }"#;
    let dir = app(&[("page", page)]);
    let mut ws = Workspace::open(dir.path(), false);
    let button = Data::map([
        ("type", "button".into()),
        ("msg", Data::map([("told", "private".into())])),
    ]);
    // Past what is copied for a view: it gets a proxy.
    let rest = (0..3000).map(|index| Data::map([("index", Data::Integer(index))]));
    let rows = std::iter::once(button).chain(rest).collect();
    ws.set_host("rows", Data::List(rows));
    let tree = ws.remote_view("page", &phone()).unwrap().tree;
    assert!(tree.to_string().contains("2999"), "it goes along");
    assert!(!tree.to_string().contains("private"));
}

#[test]
fn a_part_that_loads_for_another_screen_asks_nothing_of_the_app() {
    let eager = r#"return component {
        example = {},
        init = function() return {}, { { to = "app:command", msg = "quit" } } end,
        update = function() end,
        build = function() return ui.text "part" end,
    }"#;
    let page = r#"local eager = use "eager"
    return mod { view = function(state, app)
        return ui.column { app.window.platform == "ios" and eager { id = "a" } }
    end }"#;
    let dir = app(&[("page", page)]);
    write(dir.path(), "components/eager.luau", eager);
    let mut ws = Workspace::open(dir.path(), false);
    ws.take_requests();
    let view = ws.remote_view("page", &phone()).unwrap();
    assert_eq!(texts(&view.tree), ["part"]);
    assert!(ws.slot("page/eager#a").is_some());
    assert!(ws.take_requests().is_empty());
}

#[test]
fn a_dormant_mod_another_screen_wakes_asks_nothing_of_the_app_later() {
    let quits = r#"return mod {
        init = function() return {}, { { to = "app:command", msg = "quit" } } end,
        view = function() return ui.text "awake" end,
    }"#;
    let shows = r#"return mod { view = function() return ui.mount "pages:quits" end }"#;
    let fails = r#"return mod { view = function() error("no") end }"#;
    let dir = app(&[]);
    write(dir.path(), "main.luau", SHELL_MOD);
    let entries = crate::entries::Entries::default();
    let policy = crate::entries::RootPolicy::default();
    entries.add_root("pages", dir.path(), policy).unwrap();
    let all = [("quits", quits), ("shows", shows), ("fails", fails)];
    entries.set_on_mount(all.map(|(name, _)| format!("pages:{name}")));
    for (name, code) in all {
        write(dir.path(), &format!("{name}/main.luau"), code);
        let path = dir.path().join(name);
        entries.add_entry("pages", name, path).unwrap();
    }
    let roots = entries.apply(dir.path().into());
    let mut ws = Workspace::open_for_window(roots, false, None, Default::default());
    assert!(ws.take_requests().is_empty(), "it sleeps");
    assert!(ws.remote_view("pages:fails", &phone()).is_err());
    let view = ws.remote_view("pages:shows", &phone()).unwrap();
    assert_eq!(texts(&view.tree), ["awake"]);
    // The computer goes on, and hears nothing of it.
    ws.set_host("rows", Data::from("news"));
    ws.send("shell", "shell", "anything".into());
    assert!(ws.take_requests().is_empty());
}

/// `cargo test --release -p moonframe-core --lib tests::remote::bench -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn bench_the_second_draw() {
    let (_dir, mut ws) = opened();
    let mut few = Vec::new();
    let mut most = Vec::new();
    let mut screen = phone();
    let rows = BTreeMap::from([("rows".to_owned(), ListWindow { start: 0, len: 200 })]);
    screen.rows.insert("trip".to_owned(), rows);
    let mut bytes = (0, 0);
    for _ in 0..500 {
        let started = std::time::Instant::now();
        bytes.0 = ws
            .remote_view("trip", &phone())
            .unwrap()
            .tree
            .to_string()
            .len();
        few.push(started.elapsed());
        let started = std::time::Instant::now();
        bytes.1 = ws
            .remote_view("trip", &screen)
            .unwrap()
            .tree
            .to_string()
            .len();
        most.push(started.elapsed());
    }
    few.sort();
    most.sort();
    println!(
        "bench remote 40 rows: least {:?}, median {:?}, {} bytes",
        few[0], few[250], bytes.0
    );
    println!(
        "bench remote 200 rows: least {:?}, median {:?}, {} bytes",
        most[0], most[250], bytes.1
    );
}
