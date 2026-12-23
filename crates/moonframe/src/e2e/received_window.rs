//! A window someone sent (`received:<id>`): its controls work on it, and
//! open no window of the app's.

use super::*;

const SHELL: &str = r#"
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		return shell(state, ui.column { ui.mount "received:trip", ui.mount "plain" })
	end,
}
"#;

const CARD: &str = r#"return mod { view = function() return ui.text "card" end }"#;

/// A mod whose rows, of these classes, count a click and open the card.
fn opener(count: &str, open: &str) -> String {
    format!(
        r#"
return mod {{
	init = function() return {{ count = 0 }} end,
	update = function(state) state.count += 1 end,
	view = function(state)
		return ui.column {{
			ui.row {{ class = "{count}", msg = "add", ui.text(`count {{state.count}}`) }},
			ui.row {{ class = "{open}", window = "card", ui.text "Open" }},
		}}
	end,
}}
"#
    )
}

fn write(folder: &Path, source: &str) {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join("main.luau"), source).unwrap();
}

#[gpui_kit::test]
fn a_received_windows_controls_reach_only_itself(cx: &mut TestAppContext) {
    let sent = tempfile::tempdir().unwrap();
    write(
        &sent.path().join("trip"),
        &opener("sent-count", "sent-open"),
    );
    let dir = folder(SHELL);
    write(&dir.path().join("mods/card"), CARD);
    write(
        &dir.path().join("mods/plain"),
        &opener("plain-count", "plain-open"),
    );
    let mut window = open_in(cx, dir);
    let app = window.app.clone();
    let entries = app.read_with(window.cx, |app, cx| app.entries_for_tests(cx));
    entries
        .add_received("trip", sent.path().join("trip"))
        .unwrap();
    window.settle();
    let count = |window: &mut Window<'_>| window.cx.update(|_, cx| cx.windows().len());
    let windows = count(&mut window);

    window.click("sent-count");
    let view = app.read_with(window.cx, |app, _| {
        format!("{:?}", app.workspace.slot("received:trip").unwrap().view())
    });
    assert!(view.contains("count 1"), "{view}");
    window.click("sent-open");
    assert_eq!(count(&mut window), windows, "it opened the app's card");
    // The app's own mod, with the same row, does open it.
    window.click("plain-open");
    assert_eq!(count(&mut window), windows + 1);
}
