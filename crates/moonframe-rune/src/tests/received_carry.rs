//! A window someone sent (`received:<id>`) drags within itself on Rune too:
//! its card drops on its own bin, never on the app's, and the app's card
//! never reaches its bin.

use {
    super::*,
    moonframe_core::entries::Entries,
    std::time::{Duration, Instant},
};

/// The app's own card and bin beside the received window.
const SHELL: &str = r#"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.phase then state.log ..= `|{msg.phase} {msg.carry}` end
		return state
	end,
	view = function(state)
		return ui.row { gap = "large",
			ui.mount "received:trip",
			ui.column { gap = "large",
				ui.row { height = 40, width = 160, shrink = false, carry = "app-card", ui.text "app card" },
				ui.row { height = 80, width = 160, shrink = false, accept = { bin = true }, ui.text "app bin" },
				ui.text { "log:" .. state.log },
			},
		}
	end,
}"#;

const TRIP: &str = r#"
return mod {
	init = function() return { heard = "" } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.phase then state.heard ..= `|{msg.phase} {msg.carry}` end
	end,
	view = function(state)
		return ui.column { gap = "large",
			ui.row { height = 40, width = 160, shrink = false, carry = "sent-card", ui.text "sent card" },
			ui.row { height = 80, width = 160, shrink = false, accept = { bin = true }, ui.text "sent bin" },
			ui.text { "heard:" .. state.heard },
		}
	end,
}"#;

fn centre(window: &Runtime<Ui>, label: &str) -> (f32, f32) {
    let [x, y, w, h] = rect_of(window, |element| element.text.as_deref() == Some(label));
    (x + w / 2., y + h / 2.)
}

fn heard(window: &Runtime<Ui>) -> String {
    window
        .elements()
        .iter()
        .find_map(|element| element.text.as_deref()?.strip_prefix("heard:"))
        .unwrap_or_default()
        .to_owned()
}

/// Presses on the first of `stops`, moves through the others and lets go
/// on the last.
fn drag(window: &mut Runtime<Ui>, stops: &[&str]) {
    let points: Vec<_> = stops.iter().map(|stop| centre(window, stop)).collect();
    window.pointer_down(points[0].0, points[0].1);
    settle(window);
    for &(x, y) in &points[1..] {
        window.pointer_move(x, y);
        settle(window);
    }
    let (x, y) = points[points.len() - 1];
    window.pointer_up(x, y);
    settle(window);
}

#[test]
fn a_received_window_drags_within_itself_only() {
    let dir = folder(SHELL);
    let sent = tempfile::tempdir().unwrap();
    std::fs::write(sent.path().join("main.luau"), TRIP).unwrap();
    let entries = Entries::default();
    let mut window = open(dir.path());
    window.poll = Some(poll);
    window.state.entries = entries::EntryWatch::new(entries.clone());
    entries.add_received("trip", sent.path()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !shows(&window, "sent card") {
        assert!(
            Instant::now() < deadline,
            "the received window never showed"
        );
        window.frame(FRAME);
        std::thread::sleep(Duration::from_millis(5));
    }
    settle(&mut window);

    // Within itself: its bin hears the card over it and the drop.
    drag(&mut window, &["sent card", "sent bin"]);
    let own = heard(&window);
    assert!(own.contains("|over sent-card"), "{own}");
    assert!(own.ends_with("|drop sent-card"), "{own}");

    // Its card onto the app's bin, its card over its own bin and out to the
    // app's, and the app's card onto its bin: no bin across the line hears.
    drag(&mut window, &["sent card", "app bin"]);
    drag(&mut window, &["sent card", "sent bin", "app bin"]);
    let crossed = heard(&window);
    let after = &crossed[own.len()..];
    assert!(after.ends_with("|leave sent-card"), "{after}");
    assert!(!after.contains("drop"), "{after}");
    drag(&mut window, &["app card", "sent bin"]);
    assert_eq!(heard(&window), crossed);
    assert_eq!(logged(&window), "");

    // The app's own card still drops on the app's bin.
    drag(&mut window, &["app card", "app bin"]);
    assert!(
        logged(&window).ends_with("|drop app-card"),
        "{}",
        logged(&window)
    );
}
