//! `ui.markdown { link, held = true }`: a link's click says which keys
//! were held and how it was made, so an Option-click can be told apart.

use super::*;

const SHELL: &str = r##"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		logged(state, `{msg.url} alt={msg.alt} cmd={msg.cmd} clicks={msg.clicks}`)
	end,
	view = function(state)
		return shell(state, ui.column { class = "doc", width = 400,
			ui.markdown { text = "[sign in](https://acme.example/) and more", link = "open", held = true },
		})
	end,
}
"##;

fn click_link(window: &mut Window<'_>, modifiers: Modifiers) {
    let doc = window.bounds("doc");
    let at = point(doc.left() + px(8.), doc.top() + px(8.));
    window.cx.simulate_mouse_move(at, None, modifiers);
    window.cx.simulate_click(at, modifiers);
    window.settle();
}

#[gpui_kit::test]
fn an_option_click_on_a_link_says_so(cx: &mut TestAppContext) {
    let mut window = open(cx, SHELL);
    let alt = Modifiers {
        alt: true,
        ..Modifiers::none()
    };
    click_link(&mut window, alt);
    assert_eq!(
        window.log(),
        "|https://acme.example/ alt=true cmd=nil clicks=1"
    );
    click_link(&mut window, Modifiers::none());
    assert!(
        window
            .log()
            .ends_with("|https://acme.example/ alt=nil cmd=nil clicks=1"),
        "{}",
        window.log()
    );
}
