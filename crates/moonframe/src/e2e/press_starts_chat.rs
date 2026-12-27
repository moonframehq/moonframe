//! `app:start-chat` from a package: the user's click or Enter starts a chat,
//! and typing, a shortcut or leaving the field starts none.

use {super::*, moonframe_core::Grants};

/// Logs each chat asked for, as an app that starts them hears it.
const SHELL: &str = r#"
return mod {
	subscribe = { "app/start-chat" },
	init = function() return { log = "" } end,
	update = function(state, msg)
		if msg.topic then logged(state, msg.value.text) end
	end,
	view = function(state) return shell(state, ui.region "right") end,
}"#;

const STARTER: &str = r#"
return mod {
	region = "right",
	styles = { [".go"] = {}, [".one"] = {}, [".many"] = {} },
	keys = { ["ctrl-g"] = { value = "shortcut" } },
	update = function(state, msg)
		return state, { { to = "app:start-chat", msg = { text = msg.value, reply = "said" } } }
	end,
	view = function()
		return ui.column {
			width = 300,
			ui.row { class = "go", msg = { value = "click" }, ui.text "Go" },
			ui.row { class = "one", ui.input { id = "one", grow = true, focus = true, change = "typed", submit = "sent", blur = "left" } },
			ui.row { class = "many", ui.input { id = "many", grow = true, multiline = true, enter = "submit", change = "typed", submit = "sent" } },
		}
	end,
}"#;

#[gpui_kit::test]
fn a_click_or_enter_starts_a_chat_and_typing_none(cx: &mut TestAppContext) {
    let dir = folder(SHELL);
    let package = tempfile::tempdir().unwrap();
    let mods = package.path().join("mods/starter");
    std::fs::create_dir_all(&mods).unwrap();
    // The answer comes back to `update` too, and asks for nothing.
    let starter = STARTER.replace(
        "return state, { {",
        "if not msg.value then return state end\n\t\treturn state, { {",
    );
    std::fs::write(mods.join("main.luau"), starter).unwrap();
    let grants = Grants {
        start_chats: true,
        ..Grants::default()
    };
    let packages = [package.path().to_owned()];
    let roots = moonframe_core::Roots::with_packages(dir.path().to_owned(), packages, None)
        .granting(package.path(), grants);
    let mut window = open_in(cx, dir);
    window
        .app
        .update(window.cx, |app, _| app.workspace.set_roots(roots));
    window.settle();

    window.click("one");
    window.typed("abc");
    window.keys("ctrl-g");
    assert_eq!(window.log(), "", "typing and a shortcut");
    window.keys("enter");
    assert_eq!(window.log(), "|abc");
    // Which leaves the first field.
    window.click("many");
    window.typed("de");
    assert_eq!(window.log(), "|abc", "leaving a field, and typing");
    window.keys("enter");
    assert_eq!(window.log(), "|abc|de");
    window.click("go");
    assert_eq!(window.log(), "|abc|de|click");
}
