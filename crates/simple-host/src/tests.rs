use {super::*, std::fs};

const WINDOW: &str = r#"return mod {
    init = function(previous) return previous or { done = false } end,
    update = function(state) state.done = not state.done end,
    view = function(state, app)
        return ui.row { msg = "tick", ui.text(`{state.done} {app.window.width}`) }
    end,
}"#;

fn opened() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("mods/window-1");
    fs::create_dir_all(&window).unwrap();
    fs::write(window.join("main.luau"), WINDOW).unwrap();
    let shell = r#"return mod { view = function() return ui.mount "window-1" end }"#;
    fs::write(dir.path().join("main.luau"), shell).unwrap();
    let workspace = Workspace::open(dir.path(), false);
    assert!(workspace.problems().is_empty());
    (dir, workspace)
}

const SHOW: &[u8] = br#"{"show":{"mod":"window-1","platform":"ios","renderer":"swiftui","width":390,"height":700}}"#;

fn session() -> Session {
    Session::new(|name| name == "window-1")
}

fn text(view: &Json) -> &str {
    view["view"]["children"][0]["text"].as_str().unwrap()
}

#[test]
fn a_client_sees_a_window_and_acts_on_it() {
    let (_dir, mut workspace) = opened();
    let mut session = session();
    let first = session.receive(&mut workspace, SHOW).unwrap();
    let view = first.last().unwrap();
    assert_eq!(text(view), "false 390");
    assert!(session.refresh(&mut workspace).is_empty(), "nothing is new");

    let act = &view["view"]["msg"]["act"];
    let tap = json!({ "act": act }).to_string();
    let after = session.receive(&mut workspace, tap.as_bytes()).unwrap();
    assert_eq!(text(&after[0]), "true 390");
    assert_eq!(after.last().unwrap(), &json!({ "answered": true }));

    // A click in the computer's own window reaches the client.
    workspace.send("window-1", "window-1", "tick".into());
    assert_eq!(text(&session.refresh(&mut workspace)[0]), "false 390");
}

#[test]
fn a_stale_tap_fails_and_brings_the_view_back() {
    let (_dir, mut workspace) = opened();
    let mut session = session();
    session.receive(&mut workspace, SHOW).unwrap();
    let answer = session
        .receive(&mut workspace, br#"{"act":"gone"}"#)
        .unwrap();
    assert!(answer[0].get("failed").is_some());
    assert_eq!(text(&answer[1]), "false 390");
    assert_eq!(answer.last().unwrap(), &json!({ "answered": true }));
}

#[test]
fn a_window_that_breaks_is_said_once_and_comes_back_whole() {
    let (dir, mut workspace) = opened();
    let breaks = WINDOW.replace(
        "return ui.row",
        "if state.done and app.window.platform == 'ios' then error('no') end return ui.row",
    );
    fs::write(dir.path().join("mods/window-1/main.luau"), breaks).unwrap();
    workspace.reload();
    let mut session = session();
    session.receive(&mut workspace, SHOW).unwrap();
    workspace.send("window-1", "window-1", "tick".into());
    let answer = session.refresh(&mut workspace);
    assert_eq!(answer, [failed("this window can't be shown")]);
    assert!(session.refresh(&mut workspace).is_empty());
    workspace.send("window-1", "window-1", "tick".into());
    assert_eq!(text(&session.refresh(&mut workspace)[0]), "false 390");
}

#[test]
fn nothing_else_is_understood() {
    let (_dir, mut workspace) = opened();
    let mut session = session();
    for message in [
        r#"{"send":"window-1","msg":"tick"}"#,
        r#"{"act":"a","to":"provider:chat"}"#,
        "[]",
        "",
    ] {
        assert!(
            session.receive(&mut workspace, message.as_bytes()).is_err(),
            "{message}"
        );
    }
    let long = vec![b' '; MAX_MESSAGE + 1];
    assert!(session.receive(&mut workspace, &long).is_err());
}

#[test]
fn only_the_windows_it_may_show_are_drawn() {
    let (_dir, mut workspace) = opened();
    let mut session = session();
    session.receive(&mut workspace, SHOW).unwrap();
    for name in ["shell", "devtools", "window-1/part#a"] {
        let show = String::from_utf8_lossy(SHOW).replace("window-1", name);
        let answer = session.receive(&mut workspace, show.as_bytes()).unwrap();
        assert_eq!(answer, [failed("this window can't be shown")]);
        assert!(session.refresh(&mut workspace).is_empty());
    }
}
