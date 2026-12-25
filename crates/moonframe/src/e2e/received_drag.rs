//! A window someone sent (`received:<id>`) drags within itself: its cards
//! drop on its own targets, never on the app's, and it hears nothing the
//! app's own mods carry.

use {super::*, gpui_kit::MouseButton};

const SHELL: &str = r#"
return mod {
	init = function() return { log = "" } end,
	view = function(state)
		return shell(state, ui.row { gap = "large", ui.mount "received:trip", ui.mount "plain" })
	end,
}
"#;

/// A mod with a card and a bin, of these classes, that lists each phase
/// of a drag the bin hears, with what it carried.
fn board(card: &str, bin: &str) -> String {
    format!(
        r#"
return mod {{
	init = function() return {{ heard = "" }} end,
	update = function(state, msg)
		if type(msg) == "table" and msg.phase then
			state.heard ..= `|{{msg.phase}} {{msg.carry}}`
		end
	end,
	view = function(state)
		return ui.column {{ gap = "large",
			ui.row {{ class = "{card}", carry = "{card}", width = 160, height = 30, ui.text "card" }},
			ui.column {{ class = "{bin}", accept = "bin", width = 160, height = 60, ui.text(`heard {{state.heard}}`) }},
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

/// Presses the first of `stops`, moves through each of the others in steps
/// and lets go on the last.
fn drag(window: &mut Window<'_>, stops: &[&'static str]) {
    let points: Vec<_> = stops
        .iter()
        .map(|stop| window.bounds(stop).center())
        .collect();
    let none = Modifiers::none();
    window
        .cx
        .simulate_mouse_down(points[0], MouseButton::Left, none);
    window.settle();
    for pair in points.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        for step in 1..=8 {
            let at = start + (end - start) * (step as f32 / 8.);
            window
                .cx
                .simulate_mouse_move(at, Some(MouseButton::Left), none);
            window.settle();
        }
    }
    let last = points[points.len() - 1];
    window.cx.simulate_mouse_up(last, MouseButton::Left, none);
    window.settle();
}

fn heard(window: &mut Window<'_>, name: &str) -> String {
    window.app.read_with(window.cx, |app, _| {
        let view = format!("{:?}", app.workspace.slot(name).unwrap().view());
        let start = view.find("heard ").expect("the bin's text");
        view[start + "heard ".len()..]
            .split('"')
            .next()
            .unwrap()
            .to_owned()
    })
}

#[gpui_kit::test]
fn a_received_window_drags_within_itself_only(cx: &mut TestAppContext) {
    let sent = tempfile::tempdir().unwrap();
    write(&sent.path().join("trip"), &board("sent-card", "sent-bin"));
    let dir = folder(SHELL);
    write(
        &dir.path().join("mods/plain"),
        &board("plain-card", "plain-bin"),
    );
    let mut window = open_in(cx, dir);
    let app = window.app.clone();
    let entries = app.read_with(window.cx, |app, cx| app.entries_for_tests(cx));
    entries
        .add_received("trip", sent.path().join("trip"))
        .unwrap();
    window.settle();
    // Within itself: the bin hears it pass over and take the drop.
    drag(&mut window, &["sent-card", "sent-bin"]);
    let own = heard(&mut window, "received:trip");
    assert!(own.ends_with("|drop sent-card"), "{own}");
    assert!(own.contains("|over sent-card"), "{own}");

    // Out of it, onto the app's bin, and back across from the app's card:
    // neither side hears a thing.
    drag(&mut window, &["sent-card", "plain-bin"]);
    drag(&mut window, &["plain-card", "sent-bin"]);
    assert_eq!(heard(&mut window, "plain"), "");
    assert_eq!(heard(&mut window, "received:trip"), own);

    // The app's own mods still drag to each other as before.
    // Over its own bin, then out across to the app's: its bin hears the
    // card leave, and the app's bin still hears nothing.
    drag(&mut window, &["sent-card", "sent-bin", "plain-bin"]);
    let left = heard(&mut window, "received:trip");
    let after = &left[own.len()..];
    assert!(after.starts_with("|over sent-card"), "{after}");
    assert!(after.ends_with("|leave sent-card"), "{after}");
    assert!(!after.contains("|drop"), "{after}");
    assert_eq!(heard(&mut window, "plain"), "");

    // The app's own mods still drag to each other as before.
    drag(&mut window, &["plain-card", "plain-bin"]);
    assert!(heard(&mut window, "plain").ends_with("|drop plain-card"));
}
