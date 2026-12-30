//! A shell that hears `app/broken` is told which window broke and how, and a
//! rehearsal of its files, away from the window, breaks the same way.

use {
    super::*,
    crate::{
        Roots, SHELL,
        entries::{Rehearsal, rehearse},
    },
    std::{collections::BTreeMap, path::PathBuf},
};

const HEARS: &str = r#"return mod {
  subscribe = { "app/broken" },
  init = function() return { heard = {}, times = 0 } end,
  update = function(state, msg)
    if msg.topic == "app/broken" then state.heard = msg.value; state.times += 1 end
    return state
  end,
  view = function(_, app)
    return ui.mount { "window-1", id = "shown", props = { shown = true } }
  end,
}"#;

/// Counts, and fails once the count is told to be a word.
const COUNTS: &str = r#"return mod {
  init = function(previous) return previous or { count = 1, note = "kept" } end,
  update = function(state, msg)
    if msg.add then state.count += msg.add.by end
    if msg.set then state.count = msg.set end
    return state
  end,
  view = function(state) return ui.text(`count {state.count + 1}`) end,
}"#;

const COPY: &str = "window-1#shown";

fn app(shell: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", shell);
    write(dir.path(), "mods/window-1/main.luau", COUNTS);
    let ws = Workspace::open(Roots::new([dir.path().to_owned()]), false);
    (dir, ws)
}

fn state(ws: &Workspace) -> Data {
    ws.slot(SHELL).unwrap().state().unwrap().unwrap()
}

fn heard(ws: &Workspace) -> Vec<Data> {
    match state(ws).get("heard") {
        Some(Data::List(list)) => list.clone(),
        _ => Vec::new(),
    }
}

fn times(ws: &Workspace) -> Option<Data> {
    state(ws).get("times").cloned()
}

/// The files of the window as `source`, on a stage of their own.
fn staged(source: &str) -> tempfile::TempDir {
    let stage = tempfile::tempdir().unwrap();
    write(stage.path(), "mods/window-1/main.luau", source);
    stage
}

fn seen(ws: &Workspace, part: &Data) -> Rehearsal {
    let Some(Data::Map(state)) = ws.window_state("window-1", Some("shown")) else {
        panic!("no state");
    };
    Rehearsal {
        of: "window-1".into(),
        copy: "shown".into(),
        props: part.get("props").cloned().unwrap_or(Data::Nil),
        state,
        msg: part.get("msg").map(|msg| (COPY.to_owned(), msg.clone())),
        relaunched: false,
    }
}

fn error(part: &Data) -> String {
    match part.get("error") {
        Some(Data::String(error)) => error.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_view_that_fails_is_told_once_and_again_once_it_draws() {
    let (_dir, mut ws) = app(HEARS);
    assert_eq!(times(&ws), Some(Data::Integer(0)));
    ws.send(COPY, COPY, Data::map([("set", "a word".into())]));
    let broken = heard(&ws);
    assert_eq!(broken.len(), 1);
    assert_eq!(broken[0].get("mod"), Some(&"window-1".into()));
    assert_eq!(broken[0].get("copy"), Some(&"shown".into()));
    assert_eq!(broken[0].get("phase"), Some(&"view".into()));
    assert!(error(&broken[0]).contains("window-1"), "{broken:?}");
    ws.set_host("other", Data::Integer(1));
    assert_eq!(times(&ws), Some(Data::Integer(1)));
    ws.send(COPY, COPY, Data::map([("set", Data::Integer(3))]));
    assert!(heard(&ws).is_empty());
    assert_eq!(times(&ws), Some(Data::Integer(2)));
}

#[test]
fn a_shell_that_does_not_ask_is_told_nothing() {
    let shell = HEARS.replace(r#"subscribe = { "app/broken" },"#, "");
    let (_dir, mut ws) = app(&shell);
    ws.send(COPY, COPY, Data::map([("set", "a word".into())]));
    assert_eq!(times(&ws), Some(Data::Integer(0)));
}

#[test]
fn a_rehearsal_fails_as_the_window_did_and_a_repair_does_not() {
    let (_dir, mut ws) = app(HEARS);
    let layers: Vec<PathBuf> = Vec::new();
    // In its view, from what it keeps.
    ws.send(COPY, COPY, Data::map([("set", "a word".into())]));
    let part = heard(&ws).remove(0);
    let it = seen(&ws, &part);
    let same = rehearse(&layers, staged(COUNTS).path(), &it).unwrap();
    assert_eq!(same.errors, [error(&part)]);
    let mended = COUNTS.replace("state.count + 1", "(tonumber(state.count) or 0) + 1");
    let good = rehearse(&layers, staged(&mended).path(), &it).unwrap();
    assert!(good.errors.is_empty(), "{:?}", good.errors);
    assert_eq!(
        good.state[&"#shown".to_owned()].get("note"),
        Some(&"kept".into())
    );

    // In its update, on the message that broke it.
    ws.send(COPY, COPY, Data::map([("set", Data::Integer(3))]));
    ws.send(COPY, COPY, Data::map([("add", 2.into())]));
    let part = heard(&ws).remove(0);
    assert_eq!(part.get("phase"), Some(&"update".into()));
    let it = seen(&ws, &part);
    assert!(it.msg.is_some());
    let same = rehearse(&layers, staged(COUNTS).path(), &it).unwrap();
    assert_eq!(same.errors, [error(&part)]);
    let mended = COUNTS.replace(
        "msg.add.by",
        "(if type(msg.add) == \"table\" then msg.add.by else msg.add)",
    );
    let good = rehearse(&layers, staged(&mended).path(), &it).unwrap();
    assert!(good.errors.is_empty(), "{:?}", good.errors);
}

/// `init` hears which of the two it is, and may do another thing.
#[test]
fn a_rehearsal_starts_as_a_live_reload_does_unless_told() {
    const TELLS: &str = r#"return mod {
  init = function(previous, _, restored)
    return { count = previous and previous.count, restored = restored }
  end,
  view = function(state) return ui.text(tostring(state.restored)) end,
}"#;
    let (dir, mut ws) = app(HEARS);
    ws.send(COPY, COPY, Data::map([("set", Data::Integer(7))]));
    let mut it = seen(&ws, &Data::Nil);
    write(dir.path(), "mods/window-1/main.luau", TELLS);
    ws.reload();
    let live = ws.window_state("window-1", Some("shown")).unwrap();
    assert_eq!(it.state["#shown"].get("count"), Some(&Data::Integer(7)));
    let away = rehearse(&[], staged(TELLS).path(), &it).unwrap();
    assert_eq!(away.state.get("#shown"), live.get("#shown"));
    let part = |state: &BTreeMap<String, Data>, key| state["#shown"].get(key).cloned();
    it.relaunched = true;
    let launched = rehearse(&[], staged(TELLS).path(), &it).unwrap();
    assert_eq!(part(&launched.state, "restored"), Some(true.into()));
    assert_eq!(part(&launched.state, "count"), Some(Data::Integer(7)));
}

/// A part that is drawn and keeps nothing is told from one not drawn.
#[test]
fn a_rehearsal_tells_a_part_without_state_from_one_not_drawn() {
    const EMPTY: &str = r#"return mod {
  init = function() return nil end,
  view = function() return ui.text("empty") end,
}"#;
    let (_dir, ws) = app(HEARS);
    let mut it = seen(&ws, &Data::Nil);
    let closed = Data::map([("text", "kept".into())]);
    it.state.insert("#shown/note#one".into(), closed.clone());
    for files in [
        EMPTY.to_owned(),
        EMPTY.replace("nil", "{ f = function() end }"),
    ] {
        let done = rehearse(&[], staged(&files).path(), &it).unwrap();
        assert!(done.errors.is_empty(), "{:?}", done.errors);
        assert_eq!(done.state.get("#shown"), Some(&Data::Nil));
        assert_eq!(done.state.get("#shown/note#one"), Some(&closed));
    }
}

#[test]
fn a_file_that_does_not_load_is_told_while_the_last_good_one_draws() {
    let (dir, mut ws) = app(HEARS);
    write(dir.path(), "mods/window-1/main.luau", "return mod {");
    ws.reload();
    let part = heard(&ws).remove(0);
    assert_eq!(part.get("phase"), Some(&"load".into()));
    let it = seen(&ws, &part);
    let same = rehearse(&[], staged("return mod {").path(), &it).unwrap();
    assert_eq!(same.errors, [error(&part)]);
}
