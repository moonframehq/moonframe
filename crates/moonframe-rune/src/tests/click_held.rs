//! `held = true`: a click's message says which keys were held, in Rune as
//! in the GPUI build.

use super::*;

const CLICKS: &str = r#"
return mod {
	init = function() return { said = "nothing" } end,
	update = function(state, msg)
		if type(msg) ~= "table" then
			state.said = "bare " .. tostring(msg)
		else
			local what = msg.msg or msg.pick or "?"
			state.said = what .. " shift=" .. tostring(msg.shift == true)
		end
		return state
	end,
	view = function(state)
		return ui.column {
			gap = "large",
			ui.button { "go", msg = "go", held = true },
			ui.row { height = 40, width = 200, shrink = false, msg = { pick = "row" }, held = true, ui.text "pick row" },
			ui.button { "plain", msg = "plain" },
			ui.text { state.said },
		}
	end,
}"#;

fn shift(pressed: bool) -> KeyEvent {
    KeyEvent {
        key: Key::Modifier {
            modifier: rune::Modifier::ShiftLeft,
            pressed,
        },
        mods: Mods {
            shift: pressed,
            ..Mods::default()
        },
    }
}

fn click(window: &mut Runtime<Ui>, said: &str) {
    let [x, y, w, h] = rect_of(window, |element| element.text.as_deref() == Some(said));
    let (x, y) = (x + w / 2., y + h / 2.);
    window.pointer_down(x, y);
    window.pointer_up(x, y);
    settle(window);
}

#[test]
fn a_held_click_says_which_keys_were_held() {
    let dir = folder(CLICKS);
    let mut window = Runtime::new(
        Ui::open(dir.path().to_owned(), None),
        view,
        (600., 400.),
        Env::new(true, 2.),
    );
    settle(&mut window);

    // A plain message arrives wrapped, even with nothing held.
    click(&mut window, "go");
    assert!(shows(&window, "go shift=false"));

    window.update(|ui, tx| {
        assert!(!ui.key(&shift(true), tx));
    });
    settle(&mut window);
    click(&mut window, "go");
    assert!(shows(&window, "go shift=true"));

    // A table message gets the keys added.
    click(&mut window, "pick row");
    assert!(shows(&window, "row shift=true"));

    // Without `held`, the message is untouched.
    click(&mut window, "plain");
    assert!(shows(&window, "bare plain"));

    window.update(|ui, tx| {
        assert!(!ui.key(&shift(false), tx));
    });
    settle(&mut window);
    click(&mut window, "pick row");
    assert!(shows(&window, "row shift=false"));
}
