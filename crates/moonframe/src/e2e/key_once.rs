//! Keys and menu items that act once per press (`once`): a held key's
//! repeats send nothing, while other keys repeat as before.

use {super::*, crate::key_repeat::TYPED_AS_REPEATS};

const SHELL: &str = r##"
return mod {
	keys = { enter = "decide", right = "next" },
	once = { "enter" },
	menus = { { title = "Review", items = {
		{ label = "Approve", msg = "approve", shortcut = "a", once = true },
		{ label = "Skip", msg = "skip", shortcut = "s" },
	} } },
	init = function() return { log = "" } end,
	update = function(state, msg)
		logged(state, msg)
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.text "review",
			ui.overlay { open = true, keys = { x = "shut", y = "yes" }, once = { "x" }, content = ui.text "sheet" },
		})
	end,
}
"##;

#[gpui_kit::test]
fn a_held_key_that_acts_once_sends_once(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    for key in ["enter", "right", "a", "s", "x", "y"] {
        window.keys(key);
    }
    assert_eq!(window.log(), "|decide|next|approve|skip|shut|yes");
    // The same keys, held: only those not acting once repeat.
    TYPED_AS_REPEATS.set(true);
    for key in ["enter", "right", "a", "s", "x", "y"] {
        window.keys(key);
    }
    TYPED_AS_REPEATS.set(false);
    assert_eq!(
        window.log(),
        "|decide|next|approve|skip|shut|yes|next|skip|yes"
    );
}

/// A page whose Enter decides, under a sheet whose Enter closes it once.
const SHEET: &str = r##"
return mod {
	keys = { enter = "decide" },
	init = function() return { log = "", open = true } end,
	update = function(state, msg)
		if msg == "shut" then state.open = false end
		logged(state, msg)
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.text "page",
			ui.overlay { open = state.open, keys = { enter = "shut" }, once = { "enter" }, content = ui.text "sheet" },
		})
	end,
}
"##;

#[gpui_kit::test]
fn a_key_that_acted_once_keeps_its_repeats_once_its_sheet_closes(cx: &mut TestAppContext) {
    let mut window = open(cx, SHEET);
    window.keys("enter");
    assert_eq!(window.log(), "|shut");
    // Held: the page behind never hears its repeats.
    TYPED_AS_REPEATS.set(true);
    window.keys("enter");
    window.keys("enter");
    TYPED_AS_REPEATS.set(false);
    assert_eq!(window.log(), "|shut");
    // A new press is the page's.
    window.keys("enter");
    TYPED_AS_REPEATS.set(true);
    window.keys("enter");
    TYPED_AS_REPEATS.set(false);
    assert_eq!(window.log(), "|shut|decide|decide");
}
