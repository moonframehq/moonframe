//! The bar the host draws over a mod's window, as the main window's own.

use super::*;

const CARD: &str = r#"
return mod {
	title = "Card",
	window = { size = { width = 360, height = 240 }TITLEBAR },
	view = function(_, app)
		return ui.column { class = "card", grow = true, ui.text { `log:{app.window.titlebar} {app.window.width}x{app.window.height}` } }
	end,
}
"#;

/// The bar's height in the window of a card, how high the window is, and
/// what the card reads of it, in an app whose shell has `shell` and a card
/// that has `card` as their title bar.
fn opened(cx: &mut TestAppContext, shell: &str, card: &str) -> (Option<f32>, f32, String) {
    let dir = folder(&format!(
        r#"
return mod {{
	window = {{ {shell} }},
	update = function(state, msg)
		if msg == "open" then return state, {{ {{ to = "app:window", msg = {{ open = "card" }} }} }} end
	end,
	view = function(state) return ui.row {{ class = "open", msg = "open", ui.text "Open" }} end,
}}
"#
    ));
    let mods = dir.path().join("mods/card");
    std::fs::create_dir_all(&mods).unwrap();
    std::fs::write(mods.join("main.luau"), CARD.replace("TITLEBAR", card)).unwrap();
    let mut window = open_in(cx, dir);
    window.click("open");
    let app = window.app.clone();
    let handle = app.read_with(window.cx, |app, _| app.mod_window_handle("card"));
    let mut card = VisualTestContext::from_window(handle.unwrap().into(), window.cx);
    card.run_until_parked();
    let bar = card.debug_bounds("window-bar");
    let height = card.update(|window, _| f32::from(window.viewport_size().height));
    let view = app.read_with(&card, |app, _| {
        format!("{:?}", app.workspace.slot("card").unwrap().view())
    });
    let read = view.split("log:").nth(1).unwrap();
    let read = read.split('"').next().unwrap().to_owned();
    (bar.map(|bar| f32::from(bar.size.height)), height, read)
}

#[gpui_kit::test]
fn a_mods_window_has_the_bar_of_a_shell_that_draws_its_own(cx: &mut TestAppContext) {
    let (bar, height, read) = opened(cx, r#"titlebar = "hidden""#, "");
    let mac = cfg!(target_os = "macos");
    assert_eq!(bar, mac.then_some(crate::window_bar::HEIGHT));
    // On top of the size the mod asked for, which is what it reads.
    assert_eq!(
        height,
        if mac {
            280.
        } else {
            240.
        }
    );
    assert_eq!(read, "system 360x240");
}

#[gpui_kit::test]
fn a_mods_window_under_the_systems_bar_has_none(cx: &mut TestAppContext) {
    assert_eq!(opened(cx, "", ""), (None, 240., "system 360x240".into()));
}

#[gpui_kit::test]
fn a_mod_that_says_who_draws_its_title_bar_keeps_that(cx: &mut TestAppContext) {
    for (says, reads) in [("system", "system"), ("hidden", "hidden")] {
        let card = format!(", titlebar = \"{says}\"");
        let (bar, height, read) = opened(cx, r#"titlebar = "hidden""#, &card);
        assert_eq!((bar, height), (None, 240.), "{says}");
        assert!(read.starts_with(reads), "{read}");
    }
}
