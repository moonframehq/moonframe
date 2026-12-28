//! What a window keeps goes along with a copy of it (`app:window-state`),
//! and the one received starts from there.

use {super::*, crate::entries::Entries, std::collections::BTreeMap};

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

/// Has the shell show `name`, as Simple's does: only there is it `#shown`.
fn shows(dir: &tempfile::TempDir, name: &str) {
    let shell = format!(
        r#"return mod {{ view = function() return ui.mount {{ "{name}", id = "shown" }} end }}"#
    );
    write(dir.path(), "main.luau", &shell);
}

fn text(ws: &Workspace, key: &str) -> String {
    format!("{:?}", ws.slot(key).unwrap().view().unwrap())
}

#[test]
fn a_received_window_starts_as_the_sender_left_it() {
    let sender = app(&[("list", LIST), ("listing", LIST)]);
    shows(&sender, "list");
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
    let reader = app(&[]);
    shows(&reader, "received:trip");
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
    crate::Persist::save_state(
        &memory,
        "mod:list#shown/tally#t",
        &Data::map([("count", Data::Integer(7))]),
    );
    // An unrelated mod whose name starts alike must not be included.
    crate::Persist::save_state(
        &memory,
        "mod:listing#shown/tally#t",
        &Data::map([("count", Data::Integer(99))]),
    );
    let ws = Workspace::open_with(dir.path(), false, Some(Box::new(memory)));
    let state = ws.window_state("list", Some("shown")).unwrap();
    assert_eq!(
        state.get("#shown").and_then(|shown| shown.get("done")),
        Some(&Data::Integer(4))
    );
    assert_eq!(
        state
            .get("#shown/tally#t")
            .and_then(|child| child.get("count")),
        Some(&Data::Integer(7))
    );
    assert_eq!(ws.window_state("nobody", Some("shown")), None);
}

#[test]
fn closed_components_keep_their_saved_changes_in_window_state() {
    let toggleable = r#"
local tally = use "tally"
return mod {
  init = function(previous) return previous or { open = true } end,
  update = function(state) state.open = not state.open end,
  view = function(state)
    return ui.column { state.open and tally { id = "t" } or ui.text("closed") }
  end,
}
"#;
    let dir = app(&[("list", toggleable)]);
    shows(&dir, "list");
    write(dir.path(), "components/tally.luau", TALLY);
    let memory = Memory::default();
    let mut ws = Workspace::open_with(dir.path(), false, Some(Box::new(memory)));
    ws.send("list#shown/tally#t", "list#shown/tally#t", "add".into());
    ws.flush();
    // Close the child component so it is no longer mounted in `instances`.
    ws.send("list#shown", "list#shown", "toggle".into());
    assert!(ws.slot("list#shown/tally#t").is_none());
    let state = ws.window_state("list", Some("shown")).unwrap();
    assert_eq!(
        state
            .get("#shown/tally#t")
            .and_then(|child| child.get("count")),
        Some(&Data::Integer(1))
    );
}

#[test]
fn received_state_is_preloaded_so_drawing_reads_no_file() {
    let sent = tempfile::tempdir().unwrap();
    write(sent.path(), "trip/window/main.luau", LIST);
    write(
        sent.path(),
        "trip/state.json",
        r##"{ "#shown": { "done": 3 }, "#shown/tally#t": { "count": 5 } }"##,
    );
    let reader = app(&[]);
    shows(&reader, "received:trip");
    write(reader.path(), "components/tally.luau", TALLY);
    let entries = Entries::default();
    entries
        .add_received("trip", sent.path().join("trip/window"))
        .unwrap();
    // Remove state.json after registration: drawing must use the preloaded
    // state without touching disk on the window thread.
    fs::remove_file(sent.path().join("trip/state.json")).unwrap();
    let ws = Workspace::open(entries.apply(reader.path().into()), false);
    assert!(text(&ws, "received:trip#shown").contains("done 3"));
    assert!(text(&ws, "received:trip#shown/tally#t").contains("count 5"));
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

#[test]
fn a_window_goes_back_to_what_it_kept_and_the_files_it_had() {
    let dir = app(&[("list", LIST)]);
    shows(&dir, "list");
    write(dir.path(), "components/tally.luau", TALLY);
    let memory = Memory::default();
    let open = || Workspace::open_with(dir.path(), false, Some(Box::new(memory.clone())));
    let mut ws = open();
    ws.send("list#shown", "list#shown", "tick".into());
    ws.send("list#shown/tally#t", "list#shown/tally#t", "add".into());
    let Some(Data::Map(kept)) = ws.window_state("list", Some("shown")) else {
        panic!("nothing kept")
    };
    ws.send("list#shown", "list#shown", "tick".into());
    ws.send("list#shown/tally#t", "list#shown/tally#t", "add".into());
    // The file is back before the app hears of it.
    write(
        dir.path(),
        "mods/list/main.luau",
        &LIST.replace("done {", "back {"),
    );
    ws.restore_window("list", "shown", kept);
    assert!(text(&ws, "list#shown").contains("back 1"));
    assert!(text(&ws, "list#shown/tally#t").contains("count 1"));
    ws.flush();
    assert!(text(&open(), "list#shown").contains("back 1"));
    // With nothing to go back to, it starts as new.
    ws.restore_window("list", "shown", BTreeMap::new());
    assert!(text(&ws, "list#shown").contains("back 0"));
    assert!(text(&ws, "list#shown/tally#t").contains("count 0"));
}

/// A list whose `tally` shows while it is open.
const TOGGLED: &str = r#"
local tally = use "tally"
return mod {
  init = function(previous) return previous or { open = true } end,
  update = function(state) state.open = not state.open end,
  view = function(state)
    return ui.column { state.open and tally { id = "t" } or ui.text("closed") }
  end,
}
"#;

#[test]
fn what_was_hidden_as_a_window_went_back_does_not_keep_what_came_later() {
    let dir = app(&[("list", TOGGLED)]);
    shows(&dir, "list");
    write(dir.path(), "components/tally.luau", TALLY);
    let memory = Memory::default();
    let open = || Workspace::open_with(dir.path(), false, Some(Box::new(memory.clone())));
    let (list, tally) = ("list#shown", "list#shown/tally#t");
    let mut ws = open();
    let kept = BTreeMap::from([(
        "#shown".to_owned(),
        Data::map([("open", Data::Bool(false))]),
    )]);
    ws.send(tally, tally, "add".into());
    ws.send(list, list, "close".into());
    ws.flush();
    assert!(ws.slot(tally).is_none());
    // Saved by an instance whose id starts alike, which stays.
    let other = Data::map([("count", Data::Integer(4))]);
    crate::Persist::save_state(&memory, "mod:list#shown2/tally#t", &other);
    ws.restore_window("list", "shown", kept.clone());
    let Some(Data::Map(parts)) = ws.window_state("list", Some("shown")) else {
        panic!("nothing kept")
    };
    assert!(!parts.contains_key("#shown/tally#t"), "{parts:?}");
    ws.send(list, list, "open".into());
    assert!(text(&ws, tally).contains("count 0"));
    // What it does from then on is its own, across a close and a launch.
    ws.send(tally, tally, "add".into());
    ws.send(list, list, "close".into());
    ws.send(list, list, "open".into());
    assert!(text(&ws, tally).contains("count 1"));
    ws.flush();
    assert!(text(&open(), tally).contains("count 1"));
    // And a launch before it is drawn again finds nothing either.
    ws.restore_window("list", "shown", kept);
    ws.flush();
    let mut ws = open();
    ws.send(list, list, "open".into());
    assert!(text(&ws, tally).contains("count 0"));
    let saved = crate::Persist::state(&memory, "mod:list#shown2/tally#t");
    assert_eq!(saved, Some(other));
}

#[test]
fn a_window_closed_as_it_is_asked_for_answers_with_all_it_drew() {
    let shell = r#"
return mod {
  init = function() return { open = true } end,
  update = function(state, msg)
    if msg == "start" then
      state.open = false
      local ask = { mod = "list", id = "shown", reply = { kept = true } }
      return state, { { to = "app:window-state", msg = ask } }
    end
  end,
  view = function(state)
    return if state.open then ui.mount { "list", id = "shown" } else ui.text "gone"
  end,
}
"#;
    let dir = app(&[("list", LIST)]);
    write(dir.path(), "main.luau", shell);
    write(dir.path(), "components/tally.luau", TALLY);
    let mut ws = Workspace::open(dir.path(), false);
    ws.send("list#shown/tally#t", "list#shown/tally#t", "add".into());
    ws.send(SHELL, SHELL, "start".into());
    assert!(ws.slot("list#shown").is_none());
    let mut requests = ws.take_requests();
    let Some((_, crate::Request::WindowState(request))) = requests.pop() else {
        panic!("not asked")
    };
    // Nothing is saved yet: the answer has what was drawn.
    let answer = ws.answer_window_state(&request, BTreeMap::new());
    let tally = answer.get("state").and_then(|s| s.get("#shown/tally#t"));
    let count = tally.and_then(|tally| tally.get("count"));
    assert_eq!(count, Some(&Data::Integer(1)));
}

#[test]
fn a_window_not_shown_yet_starts_from_what_it_is_given() {
    let dir = app(&[("list", LIST)]);
    write(dir.path(), "components/tally.luau", TALLY);
    let mut ws = Workspace::open(dir.path(), false);
    let kept = Data::map([("done", Data::Integer(7))]);
    ws.restore_window(
        "list",
        "shown",
        BTreeMap::from([("#shown".to_owned(), kept)]),
    );
    shows(&dir, "list");
    ws.reload();
    assert!(text(&ws, "list#shown").contains("done 7"));
    // As a picture, for a list of versions.
    let sketch = format!("{:?}", ws.window_sketch("list", Some("shown")).unwrap());
    assert!(sketch.contains("marks"), "{sketch}");
}
