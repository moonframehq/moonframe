//! What a window keeps goes along with a copy of it (`app:window-state`),
//! and the one received starts from there.

use {super::*, crate::entries::Entries};

const LIST: &str = r#"
local tally = use "tally"
return mod {
  init = function(previous) return previous or { done = 0 } end,
  update = function(state) state.done += 1 end,
  view = function(state) return ui.column { ui.text(`done {state.done}`), tally { id = "t" } } end,
}
"#;

const TALLY: &str = r#"
return component {
  title = "Tally",
  init = function(previous) return previous or { count = 0 } end,
  update = function(state) state.count += 1 end,
  build = function(_, state) return ui.text(`count {state.count}`) end,
}
"#;

fn host(name: &str) -> String {
    format!(
        r#"return mod {{ view = function() return ui.mount {{ "{name}", id = "shown" }} end }}"#
    )
}

fn text(ws: &Workspace, key: &str) -> String {
    format!("{:?}", ws.slot(key).unwrap().view().unwrap())
}

#[test]
fn a_received_window_starts_as_the_sender_left_it() {
    let sender = app(&[("list", LIST), ("host", &host("list")), ("listing", LIST)]);
    write(sender.path(), "components/tally.luau", TALLY);
    let mut ws = Workspace::open(sender.path(), false);
    ws.send("list#shown", "list#shown", "tick".into());
    ws.send("list#shown/tally#t", "list#shown/tally#t", "add".into());
    let state = ws.window_state("list", Some("shown")).unwrap();
    let Data::Map(parts) = &state else {
        panic!("{state:?}")
    };
    // Not `listing`, whose name only starts alike.
    assert_eq!(parts.keys().map(String::as_str).collect::<Vec<_>>(), [
        "",
        "#shown",
        "#shown/tally#t",
        "/tally#t"
    ]);

    let sent = tempfile::tempdir().unwrap();
    write(sent.path(), "trip/window/main.luau", LIST);
    write(
        sent.path(),
        "trip/state.json",
        r##"{ "#shown": { "done": 1 }, "#shown/tally#t": { "count": 1 } }"##,
    );
    let reader = app(&[("host", &host("received:trip"))]);
    write(reader.path(), "components/tally.luau", TALLY);
    let entries = Entries::default();
    entries
        .add_received("trip", sent.path().join("trip/window"))
        .unwrap();
    let memory = Memory::default();
    let open = || {
        Workspace::open_with(
            entries.apply(reader.path().into()),
            false,
            Some(Box::new(memory.clone())),
        )
    };
    let mut ws = open();
    assert!(text(&ws, "received:trip#shown").contains("done 1"));
    assert!(text(&ws, "received:trip#shown/tally#t").contains("count 1"));
    // What its reader does is kept over what it came with.
    ws.send("received:trip#shown", "received:trip#shown", "tick".into());
    ws.flush();
    assert!(text(&open(), "received:trip#shown").contains("done 2"));
}

#[test]
fn a_window_not_drawn_is_sent_as_it_was_saved() {
    let dir = app(&[("list", LIST)]);
    write(dir.path(), "components/tally.luau", TALLY);
    let memory = Memory::default();
    crate::Persist::save_state(
        &memory,
        "mod:list#shown",
        &Data::map([("done", Data::Integer(4))]),
    );
    let ws = Workspace::open_with(dir.path(), false, Some(Box::new(memory)));
    let state = ws.window_state("list", Some("shown")).unwrap();
    assert_eq!(
        state.get("#shown").and_then(|shown| shown.get("done")),
        Some(&Data::Integer(4))
    );
    assert_eq!(ws.window_state("nobody", Some("shown")), None);
}

#[test]
fn a_window_someone_sent_draws_a_map_that_needs_no_key() {
    let sent = tempfile::tempdir().unwrap();
    write(
        sent.path(),
        "trip/main.luau",
        r#"return mod { view = function() return ui.map { pins = { { lat = 1, lon = 2 } } } end }"#,
    );
    let dir = app(&[]);
    let entries = Entries::default();
    entries
        .add_received("trip", sent.path().join("trip"))
        .unwrap();
    let ws = Workspace::open(entries.apply(dir.path().into()), false);
    let slot = ws.slot("received:trip").unwrap();
    assert_eq!(slot.error(), None);
    assert!(
        matches!(slot.view(), Some(Node::Map(_))),
        "{:?}",
        slot.view()
    );
}
