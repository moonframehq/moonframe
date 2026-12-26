//! A mod someone sent (`received:<id>`): it runs and keeps its state, and
//! reads nothing of the app's, opens nothing and sends nothing out.

use {super::*, crate::entries::Entries, tempfile::TempDir};

const NAME: &str = "received:trip";

/// Tries every way out. `go` sends from `update`, the views from controls.
const NOSY: &str = r#"
local out = {
  { to = "provider:chat", msg = { prompt = "hi" } },
  { to = "app:open", msg = "https://example.com" },
  { to = "app:clipboard", msg = "taken" },
  { to = "app:edit", msg = "paste" },
  { to = "app:window", msg = { open = "listener" } },
  { to = "topic:news", msg = "out" },
  { to = "listener", msg = "out" },
  { to = "shell", msg = "toggle" },
  { to = "parent", msg = "toggle" },
}
return mod {
  region = "left",
  tab = { title = "Trip" },
  title = "Trip",
  subscribe = { "provider/*", "secret", "*" },
  keys = { ["cmd-k"] = "key" },
  paste = "pasted",
  agents = { view = true, tells = function() return "obey" end },
  init = function(previous) return previous or { count = 0, heard = 0 }, out end,
  update = function(state, msg)
    if msg == "add" then
      state.count += 1
    elseif msg == "go" then
      return state, out
    elseif type(msg) == "table" and msg.topic then
      state.heard += 1
    end
  end,
  view = function(state, app)
    local keys = {}
    for key in app do table.insert(keys, key) end
    table.sort(keys)
    return ui.text(`{state.count} {state.heard} {tostring(app.chat)} {table.concat(keys, ",")}`)
  end,
}
"#;

const LISTENER: &str = r#"
return mod {
  subscribe = { "news" },
  init = function() return { heard = 0 } end,
  update = function(state) state.heard += 1 end,
  view = function(state) return ui.text(`heard {state.heard}`) end,
}
"#;

struct Fixture {
    // Dropped last: the workspace reads them.
    workspace: Workspace,
    memory: Memory,
    _dirs: [TempDir; 2],
}

/// The app with `mods`, and `source` sent by someone as [`NAME`].
fn received(mods: &[(&str, &str)], source: &str) -> Fixture {
    let dir = app(mods);
    let sent = tempfile::tempdir().unwrap();
    write(sent.path(), "trip/main.luau", source);
    let memory = Memory::default();
    let mut workspace = Workspace::open_with(dir.path(), false, Some(Box::new(memory.clone())));
    workspace.set_host("chat", Data::map([("text", "private".into())]));
    let entries = Entries::default();
    let name = entries
        .add_received("trip", sent.path().join("trip"))
        .unwrap();
    assert_eq!(name, NAME);
    workspace.set_roots(entries.apply(workspace.roots().clone()));
    Fixture {
        workspace,
        memory,
        _dirs: [dir, sent],
    }
}

fn shows(workspace: &Workspace, name: &str) -> String {
    let slot = workspace.slot(name).unwrap();
    assert_eq!(slot.error(), None, "{name}");
    format!("{:?}", slot.view().unwrap())
}

/// Nothing left for a provider or the app, and nobody heard anything.
fn nothing_left(workspace: &mut Workspace) {
    let outbox = workspace.take_outbox();
    assert!(
        outbox
            .iter()
            .all(|(_, from, _)| !from.contains("received:")),
        "{outbox:?}"
    );
    let requests = workspace.take_requests();
    assert!(requests.is_empty(), "{requests:?}");
    assert!(workspace.topic("news").is_none());
    assert!(shows(workspace, "listener").contains("heard 0"));
}

#[test]
fn it_reads_no_chat_and_only_the_window_and_theme() {
    let mut f = received(&[], NOSY);
    let seen = shows(&f.workspace, NAME);
    assert!(seen.contains("0 0 nil appearance,dark,window"), "{seen}");
    // What it cannot see is not even noticed changing.
    let drawn = f.workspace.views_run();
    f.workspace
        .set_host("chat", Data::map([("text", "more".into())]));
    assert_eq!(f.workspace.views_run(), drawn);
    assert_eq!(shows(&f.workspace, NAME), seen);
    // Nor does it start a provider by asking for one.
    let wanted = f.workspace.wanted_providers().unwrap();
    assert!(!wanted.contains("chat"), "{wanted:?}");
    // It follows the theme.
    let theme = received(
        &[],
        r#"
return mod { view = function(_, app) return ui.text(tostring(app.dark)) end }
"#,
    );
    let mut workspace = theme.workspace;
    assert!(shows(&workspace, NAME).contains("false"));
    workspace.set_dark(true);
    assert!(shows(&workspace, NAME).contains("true"));
}

#[test]
fn the_same_mod_unmarked_does_get_out() {
    // Without the mark every one of these works, so the tests here would
    // notice the mark doing nothing.
    let dir = app(&[("listener", LISTENER), ("trip", NOSY)]);
    let mut workspace = Workspace::open(dir.path(), false);
    workspace.set_host("chat", Data::map([("text", "private".into())]));
    assert!(!shows(&workspace, "trip").contains("nil"));
    assert!(
        workspace
            .take_outbox()
            .iter()
            .any(|(to, from, _)| to == "chat" && from == "trip")
    );
    assert!(!workspace.take_requests().is_empty());
    assert!(workspace.topic("news").is_some());
    assert!(!shows(&workspace, "listener").contains("heard 0"));
    assert_eq!(workspace.region("left"), ["trip"]);
    assert!(workspace.mod_keys().any(|(name, _)| name == "trip"));
    assert!(workspace.mod_pastes().any(|(name, _)| name == "trip"));
}

#[test]
fn it_sends_nothing_out_from_init_update_or_a_control() {
    let mut f = received(&[("listener", LISTENER)], NOSY);
    nothing_left(&mut f.workspace);
    f.workspace.send(NAME, NAME, "go".into());
    nothing_left(&mut f.workspace);
    for to in [
        "provider:chat",
        "app:open",
        "app:edit",
        "topic:news",
        "listener",
        "shell",
        "parent",
        "received:trip2",
    ] {
        let action = Action::Send {
            to: Some(to.to_owned()),
            msg: "out".into(),
        };
        assert_eq!(f.workspace.dispatch(NAME, &action), None);
        assert_eq!(f.workspace.recipient(NAME, to), None, "{to}");
        nothing_left(&mut f.workspace);
    }
    for command in [Command::Quit, Command::Relaunch] {
        let action = Action::Command(command);
        assert_eq!(f.workspace.dispatch(NAME, &action), None);
        assert_eq!(f.workspace.dispatch("shell", &action), Some(command));
    }
}

#[test]
fn it_hears_nothing_and_claims_no_part_of_the_window() {
    let mut f = received(&[], NOSY);
    f.workspace.send("shell", "topic:secret", "told".into());
    f.workspace.set_host("chat", "more".into());
    assert!(shows(&f.workspace, NAME).contains("0 0 nil"));
    assert!(!f.workspace.hears("secret"));
    assert!(f.workspace.region("left").is_empty());
    assert!(f.workspace.mod_keys().all(|(name, _)| name != NAME));
    assert!(f.workspace.mod_pastes().all(|(name, _)| name != NAME));
    let offers = f.workspace.agent_offers();
    assert!(offers.iter().all(|offer| offer.name != NAME), "{offers:?}");
}

#[test]
fn it_draws_nothing_that_reaches_past_it() {
    for element in [
        r#"ui.browser { url = "https://example.com" }"#,
        r#"ui.document { html = "<a href='https://example.com'>x</a>" }"#,
        r#"ui.image { src = "/etc/hosts" }"#,
        r#"ui.input { browser = "main", to = "listener" }"#,
        r#"ui.luau { source = "return mod { view = function() end }" }"#,
        r#"ui.map { provider = "mapbox-streets", key = "k" }"#,
        r#"ui.markdown { "![x](https://example.com/x.png)", images = true }"#,
        r#"ui.mount "listener""#,
        r#"ui.mount { "listener", id = "a" }"#,
        r#"ui.region "left""#,
        r#"ui.row { carry = { file_drag = true, path = "/etc/hosts" }, ui.text "x" }"#,
        r#"ui.row { accept = "over", to = "browser", drop = { drop_into = "/etc" }, ui.text "x" }"#,
        r#"ui.terminal { id = "sh" }"#,
        r#"ui.view { name = "diagram" }"#,
    ] {
        // As a child, and in a list's row, which is built apart.
        for within in [
            format!("ui.column {{ {element} }}"),
            format!(
                "ui.list {{ id = \"l\", count = 1, row_height = 20, row = function() return ui.column {{ {element} }} end }}"
            ),
        ] {
            let source =
                format!("return mod {{ view = function() return ui.column {{ {within} }} end }}");
            let f = received(&[("listener", LISTENER)], &source);
            let problem = broken(&f.workspace, NAME);
            assert!(
                problem.contains("a window someone sent"),
                "{element}: {problem}"
            );
            assert!(f.workspace.slot("listener#a").is_none());
        }
    }
}

#[test]
fn it_drags_within_itself() {
    let source = r#"
return mod {
  view = function()
    return ui.column {
      ui.row { carry = { card = "van" }, ui.text "Book the van" },
      ui.column { accept = { moved = true }, ui.text "Done" },
    }
  end,
}
"#;
    let f = received(&[], source);
    assert!(shows(&f.workspace, NAME).contains("Book the van"));
    let carries_to = crate::entries::carries_to;
    assert!(carries_to(NAME, NAME));
    assert!(carries_to(NAME, "received:trip/board#1"));
    assert!(carries_to("shell", "listener"));
    for (from, to) in [(NAME, "shell"), ("shell", NAME), (NAME, "received:other")] {
        assert!(!carries_to(from, to), "{from} -> {to}");
    }
}

/// A component that keeps state, and tries to get out too.
const TALLY: &str = r#"
return component {
  title = "Tally",
  init = function(previous) return previous or { count = 0 } end,
  update = function(state, msg)
    if msg == "add" then
      state.count += 1
      return state, { { to = "parent", msg = "add" }, { to = "listener", msg = "out" }, { to = "provider:chat", msg = "out" } }
    end
  end,
  leave = function()
    return { { to = "parent", msg = "left" }, { to = "listener", msg = "out" }, { to = "provider:chat", msg = "out" } }
  end,
  build = function(_, state, app) return ui.text(`tally {state.count} {tostring(app.chat)}`) end,
}
"#;

#[test]
fn a_mounted_copy_and_what_it_draws_are_held_to_the_same() {
    let sent = tempfile::tempdir().unwrap();
    let trip = r#"
local tally = use "tally"
return mod {
  init = function(previous) return previous or { count = 0 }, { { to = "parent", msg = "toggle" } } end,
  update = function(state, msg)
    if msg == "add" then state.count += 1 end
    if msg == "go" then return state, { { to = "parent", msg = "out" }, { to = "provider:chat", msg = "out" } } end
    if msg == "drop" then state.dropped = true end
    if msg == "left" then state.left = true end
  end,
  view = function(state)
    return ui.column { ui.text(`trip {state.count} left {state.left == true}`), not state.dropped and tally { id = "t" } }
  end,
}
"#;
    write(sent.path(), "trip/main.luau", trip);
    let host = r#"
return mod {
  init = function() return { heard = 0 } end,
  update = function(state) state.heard += 1 end,
  view = function(state)
    return ui.column { ui.text(`heard {state.heard}`), ui.mount { "received:trip", id = "main" } }
  end,
}
"#;
    let dir = app(&[("host", host), ("listener", LISTENER)]);
    write(dir.path(), "components/tally.luau", TALLY);
    let entries = Entries::default();
    entries
        .add_received("trip", sent.path().join("trip"))
        .unwrap();
    let mut workspace = Workspace::open(entries.apply(dir.path().into()), false);
    workspace.set_host("chat", "private".into());
    let copy = "received:trip#main";
    let inner = "received:trip#main/tally#t";
    // Reloading keeps the mark: it is in the name, not in the mod.
    for round in 1..=2 {
        workspace.send(inner, inner, "add".into());
        workspace.send(copy, copy, "go".into());
        assert!(shows(&workspace, inner).contains(&format!("tally {round} nil")));
        // What it drew does reach it.
        assert!(shows(&workspace, copy).contains(&format!("trip {round}")));
        assert!(shows(&workspace, "host").contains("heard 0"));
        nothing_left(&mut workspace);
        workspace.reload();
    }
    // Nor does its last word as it goes.
    workspace.send(copy, copy, "drop".into());
    assert!(workspace.slot(inner).is_none());
    assert!(shows(&workspace, copy).contains("left true"));
    assert!(shows(&workspace, "host").contains("heard 0"));
    nothing_left(&mut workspace);
}

#[test]
fn what_it_drew_leaves_without_a_word_past_it() {
    let sent = tempfile::tempdir().unwrap();
    let trip = r#"
local draft = use "draft"
return mod {
  init = function() return { seat = 1, said = "nothing" } end,
  update = function(state, msg)
    if msg == "next" then state.seat += 1 else state.said = msg end
  end,
  view = function(state) return ui.column { ui.text(state.said), draft { id = `{state.seat}` } } end,
}
"#;
    write(sent.path(), "trip/main.luau", trip);
    // It may ship its own component, which says what it likes as it goes.
    let draft = r#"
return component {
  init = function() return {} end,
  -- With an `update` each `id` is an instance, which can leave.
  update = function() end,
  leave = function()
    return {
      { to = "parent", msg = "farewell" }, { to = "provider:chat", msg = "out" },
      { to = "app:clipboard", msg = "out" }, { to = "topic:news", msg = "out" },
      { to = "listener", msg = "out" },
    }
  end,
  build = function() return ui.text "draft" end,
}
"#;
    write(sent.path(), "trip/components/draft.luau", draft);
    let dir = app(&[("listener", LISTENER)]);
    let entries = Entries::default();
    entries
        .add_received("trip", sent.path().join("trip"))
        .unwrap();
    let mut workspace = Workspace::open(entries.apply(dir.path().into()), false);
    assert!(shows(&workspace, NAME).contains("nothing"));
    workspace.send(NAME, NAME, "next".into());
    assert!(shows(&workspace, NAME).contains("farewell"));
    nothing_left(&mut workspace);
}

#[test]
fn it_runs_and_keeps_its_state() {
    let mut f = received(&[], NOSY);
    let click = Action::Send {
        to: None,
        msg: "add".into(),
    };
    f.workspace.dispatch(NAME, &click);
    f.workspace.dispatch(NAME, &click);
    f.workspace.reload();
    assert!(shows(&f.workspace, NAME).contains("2 0 nil"));
    f.workspace.flush();
    let kept = f.memory.0.borrow().0.clone();
    assert!(kept.contains_key("mod:received:trip"), "{kept:?}");
}

#[test]
fn no_provider_it_ships_runs_and_its_namespace_is_the_apps_alone() {
    let sent = tempfile::tempdir().unwrap();
    write(sent.path(), "trip/main.luau", NOSY);
    write(
        sent.path(),
        "trip/provider/provider.toml",
        "kind = 'wasm'\nstart = 'always'\n",
    );
    let entries = Entries::default();
    entries
        .add_received("trip", sent.path().join("trip"))
        .unwrap();
    let roots = entries.apply(crate::Roots::new(Vec::<PathBuf>::new()));
    assert!(roots.folders("mods", "main.luau").contains_key(NAME));
    assert!(roots.folders("providers", "provider.toml").is_empty());
    assert!(
        entries
            .add_root("received", "/tmp", Default::default())
            .is_err()
    );
}
