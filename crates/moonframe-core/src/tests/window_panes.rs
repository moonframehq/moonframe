//! A mounted copy of a mod moved to a window of its own and back
//! (`app:window` with an `id`): it is one and the same all along.
use {
    super::*,
    crate::{Request, SHELL, WindowRequest, WindowState},
};

/// Shows the copy `site#page`, or has it in a window: `out` and `back`.
const SHELL_MOD: &str = r#"return mod {
    init = function(previous) return previous or { out = false } end,
    update = function(state, msg)
        if msg == "out" then
            state.out = true
            return state, { { to = "app:window", msg = { open = "site", id = "page", props = { pane = "page" } } } }
        elseif msg == "none" then
            return state, { { to = "app:window", msg = { open = "nowhere", id = "page" } } }
        elseif msg == "back" then
            state.out = false
        end
    end,
    view = function(state)
        if state.out then return ui.text "elsewhere" end
        return ui.mount { "site", id = "page", props = { pane = "page" } }
    end,
}"#;

/// Counts what it hears and how often it started or was let go.
const SITE: &str = r#"return mod {
    init = function(previous, props)
        local state = previous or { n = 0, starts = 0 }
        state.starts += 1
        return state
    end,
    update = function(state) state.n += 1 end,
    view = function(state, app, props)
        return ui.text(`{props and props.pane} {state.n} {state.starts} {app.window.width}`)
    end,
}"#;

const PAGE: &str = "site#page";

fn text(ws: &Workspace) -> String {
    match ws.slot(PAGE).and_then(|slot| slot.view()) {
        Some(Node::Text(text)) => text.text.to_string(),
        other => panic!("expected text, got {other:?}"),
    }
}

fn wide(width: u32) -> WindowState {
    WindowState {
        size: Some((width, 700)),
        ..WindowState::default()
    }
}

fn opened() -> (tempfile::TempDir, Workspace) {
    let dir = app(&[("site", SITE)]);
    write(dir.path(), "main.luau", SHELL_MOD);
    let mut ws = Workspace::open(dir.path(), false);
    ws.set_window(wide(680));
    ws.send(SHELL, PAGE, "one".into());
    (dir, ws)
}

#[test]
fn a_copy_moves_to_its_window_and_back_as_it_was() {
    let (_dir, mut ws) = opened();
    assert_eq!(text(&ws), "page 1 1 680");
    ws.send(SHELL, SHELL, "out".into());
    // The view draws it no more, and the window is not open yet.
    assert_eq!(text(&ws), "page 1 1 680");
    let asked = ws.take_requests();
    let [(from, Request::Window(WindowRequest::Pane(pane)))] = &asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!(pane.instance.key(from), PAGE);
    ws.set_mod_window(PAGE, Some(wide(1000)));
    ws.send(SHELL, PAGE, "two".into());
    assert_eq!(text(&ws), "page 2 1 1000");
    // Drawn by the view again before the window goes.
    ws.send(SHELL, SHELL, "back".into());
    ws.set_mod_window(PAGE, None);
    assert_eq!(text(&ws), "page 2 1 680");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_copy_only_its_window_showed_goes_with_it() {
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, "out".into());
    ws.set_mod_window(PAGE, Some(wide(1000)));
    ws.set_mod_window(PAGE, None);
    assert!(ws.slot(PAGE).is_none());
    // One whose window never opened, too.
    ws.send(SHELL, SHELL, "out".into());
    assert!(ws.slot(PAGE).is_some());
    ws.set_mod_window(PAGE, None);
    assert!(ws.slot(PAGE).is_none());
}

#[test]
fn a_mod_that_is_not_there_opens_no_window() {
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, "none".into());
    assert!(ws.take_requests().is_empty());
    let problems = format!("{:?}", ws.problems());
    assert!(problems.contains("no mod named `nowhere`"), "{problems}");
}

#[test]
fn one_too_many_is_heard_and_keeps_nothing() {
    let dir = app(&[("site", SITE)]);
    write(
        dir.path(),
        "main.luau",
        r#"return mod {
            init = function() return { heard = "" } end,
            update = function(state, msg)
                if type(msg) == "table" then
                    state.heard = `{msg.gone} {msg.refused}`
                    return state
                end
                return state, { { to = "app:window", msg = { open = "site", id = msg, closed = { gone = msg } } } }
            end,
            view = function(state) return ui.text(state.heard) end,
        }"#,
    );
    let mut ws = Workspace::open(dir.path(), false);
    let mut opened = 0;
    let refused = (0..64).map(|n| format!("p{n}")).find(|id| {
        ws.send(SHELL, SHELL, id.as_str().into());
        let asked = ws.take_requests().len();
        opened += asked;
        asked == 0
    });
    let refused = refused.expect("there is an end to them");
    assert_eq!(ws.window_panes().count(), opened);
    assert!(ws.slot(&format!("site#{refused}")).is_none());
    let heard = match ws.slot(SHELL).and_then(|slot| slot.view()) {
        Some(Node::Text(text)) => text.text.to_string(),
        other => panic!("{other:?}"),
    };
    assert!(
        heard.starts_with(&refused) && heard.contains("open already"),
        "{heard}"
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
