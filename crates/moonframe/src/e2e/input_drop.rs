//! Files dropped on a field's text: its mod hears them with the place they
//! were let go at, a caret shows it before, and `agent-chat` writes their
//! markers there.

use {
    super::*,
    gpui_kit::{ExternalPaths, FileDropEvent, Hsla, ScaledPixels, component::ActiveTheme as _},
    std::path::PathBuf,
};

const FIELD: &str = r##"
return mod {
	init = function() return { log = "", value = "one two" } end,
	update = function(state, msg)
		if msg == "clear" then
			state.value = ""
		elseif msg.paths then
			logged(state, `{msg.from or "field"} {msg.value}@{msg.caret} {table.concat(msg.paths, ",")}`)
			if msg.caret then
				return state, { { to = "app:edit", msg = { field = "draft", insert = "X" } } }
			end
		else
			logged(state, `typed {msg.value}`)
		end
	end,
	view = function(state)
		return shell(state, ui.column {
			class = "page",
			drop = { from = "page" },
			ui.row { class = "draft", ui.input { id = "draft", grow = true, multiline = true, value = state.value, change = "typed", drop = "dropped" } },
			ui.row { class = "clear", msg = "clear", ui.text "Clear" },
		})
	end,
}
"##;

fn enter(window: &mut Window<'_>, at: Point<Pixels>, paths: &[&str]) {
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    window.cx.simulate_event(FileDropEvent::Entered {
        position: at,
        paths: ExternalPaths(paths.into()),
    });
    window.settle();
}

fn drop_at(window: &mut Window<'_>, at: Point<Pixels>, paths: &[&str]) {
    enter(window, at, paths);
    window
        .cx
        .simulate_event(FileDropEvent::Submit { position: at });
    window.settle();
}

/// Just inside the start of the text of the field in `class`.
fn text_start(window: &mut Window<'_>, class: &'static str) -> Point<Pixels> {
    let field = window.bounds(class);
    point(field.left() + px(10.), field.top() + px(12.))
}

/// Where the field `id` of `owner` puts the caret at `offset`.
fn place(window: &mut Window<'_>, owner: &str, id: &str, offset: usize) -> Point<Pixels> {
    let app = window.app.clone();
    window.cx.update(|_, cx| {
        let inputs = app.read(cx).inputs.clone();
        let editor = inputs.test_field(owner, id).unwrap();
        let caret = editor.caret_bounds(offset, cx).unwrap();
        caret.center()
    })
}

/// The carets drawn in the accent colour, two pixels wide.
fn carets(window: &mut Window<'_>) -> Vec<Bounds<ScaledPixels>> {
    window.cx.update(|window, cx| {
        let accent: Hsla = cx.theme().primary;
        let wide = 2. * window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                quad.background.as_solid() == Some(accent)
                    && (quad.bounds.size.width.0 - wide).abs() < 0.1
            })
            .map(|quad| quad.bounds)
            .collect()
    })
}

#[gpui_kit::test]
fn files_dropped_in_the_text_say_where_and_one_edit_writes_there(cx: &mut TestAppContext) {
    let mut window = open(cx, FIELD);
    let at = place(&mut window, "shell", "draft", 4);
    drop_at(&mut window, at, &["/tmp/a.png", "/tmp/b.png"]);
    // The column around it hears nothing; the edit is told as typing is.
    assert_eq!(
        window.log(),
        "|field one two@4 /tmp/a.png,/tmp/b.png|typed one Xtwo"
    );
    // The field has the keyboard, after what was written.
    window.typed("!");
    assert!(
        window.log().ends_with("|typed one X!two"),
        "{}",
        window.log()
    );
}

#[gpui_kit::test]
fn a_dropped_file_is_the_mods_to_show(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("sun.png");
    std::fs::write(&file, "").unwrap();
    let real = file.canonicalize().unwrap();
    let mut window = open(cx, FIELD);
    assert!(!crate::render::images::is_granted("shell", &real));
    let at = place(&mut window, "shell", "draft", 4);
    drop_at(&mut window, at, &[file.to_str().unwrap()]);
    assert!(crate::render::images::is_granted("shell", &real));
    assert!(!crate::render::images::is_granted("other", &real));
}

#[gpui_kit::test]
fn files_dropped_beside_the_field_go_to_what_is_around_it(cx: &mut TestAppContext) {
    let mut window = open(cx, FIELD);
    let at = window.bounds("clear").center();
    drop_at(&mut window, at, &["/tmp/a.png"]);
    assert_eq!(window.log(), "|page nil@nil /tmp/a.png");
}

#[gpui_kit::test]
fn a_caret_follows_the_files_and_leaves_with_them(cx: &mut TestAppContext) {
    let mut window = open(cx, FIELD);
    assert!(carets(&mut window).is_empty());
    let first = place(&mut window, "shell", "draft", 0);
    enter(&mut window, first, &["/tmp/a.png"]);
    let start = carets(&mut window);
    assert_eq!(start.len(), 1, "{start:?}");
    let fourth = place(&mut window, "shell", "draft", 4);
    window
        .cx
        .simulate_event(FileDropEvent::Pending { position: fourth });
    window.settle();
    let moved = carets(&mut window);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert!(moved[0].origin.x > start[0].origin.x);
    // Off the field, though still in the window.
    let beside = window.bounds("clear").center();
    window
        .cx
        .simulate_event(FileDropEvent::Pending { position: beside });
    window.settle();
    assert!(carets(&mut window).is_empty());
    window
        .cx
        .simulate_event(FileDropEvent::Pending { position: fourth });
    window.settle();
    assert_eq!(carets(&mut window).len(), 1);
    window.cx.simulate_event(FileDropEvent::Exited);
    window.settle();
    assert!(carets(&mut window).is_empty());
}

#[gpui_kit::test]
fn an_empty_field_takes_files_after_a_key_press(cx: &mut TestAppContext) {
    let mut window = open(cx, FIELD);
    window.click("clear");
    window.keys("escape");
    let at = text_start(&mut window, "draft");
    enter(&mut window, at, &["/tmp/a.png"]);
    assert_eq!(carets(&mut window).len(), 1);
    window
        .cx
        .simulate_event(FileDropEvent::Submit { position: at });
    window.settle();
    assert!(
        window.log().starts_with("|field @0 /tmp/a.png"),
        "{}",
        window.log()
    );
}

const CHAT: &str = r#"
local agent_chat = use "agent-chat"
return mod {
	init = function() return { log = "" } end,
	update = function(state, msg)
		if type(msg) == "table" and msg.prompt then
			logged(state, msg.prompt .. "<" .. table.concat(msg.files or {}, ",") .. ">")
		end
	end,
	view = function(state)
		return shell(state, agent_chat {
			id = "test", chat = "c", to = "parent",
			view = { id = "c", status = "live", view = {
				status = "idle", accepts = true, rows = {}, permissions = {}, queue = {},
				settings = {}, activities = {}, commands = {},
			} },
		})
	end,
}"#;

#[gpui_kit::test]
fn a_chat_names_dropped_files_where_they_land(cx: &mut TestAppContext) {
    const OWNER: &str = "shell/agent-chat#test";
    let mut window = open(cx, CHAT);
    window.typed("use  by day");
    let at = place(&mut window, OWNER, "prompt", 4);
    drop_at(&mut window, at, &["/tmp/a/sun.png"]);
    window.typed("é");
    // Another of that name, at the end; the first again adds only its name.
    let at = place(&mut window, OWNER, "prompt", "use [sun.png]é by day".len());
    drop_at(&mut window, at, &["/tmp/b/sun.png", "/tmp/a/sun.png"]);
    window.keys("enter");
    assert_eq!(
        window.log(),
        "|use [sun.png]é by day [sun.png 2] [sun.png]</tmp/a/sun.png,/tmp/b/sun.png>"
    );
}

#[gpui_kit::test]
fn a_drop_inside_a_name_goes_beside_it(cx: &mut TestAppContext) {
    const OWNER: &str = "shell/agent-chat#test";
    let mut window = open(cx, CHAT);
    window.typed("use  by day");
    let at = place(&mut window, OWNER, "prompt", 4);
    drop_at(&mut window, at, &["/tmp/sun.png"]);
    // `[sun.png]` is bytes 4 to 13: the caret shows at its nearer edge.
    for (inside, edge) in [(6, 4), (11, 13)] {
        let at = place(&mut window, OWNER, "prompt", inside);
        let edge = place(&mut window, OWNER, "prompt", edge);
        enter(&mut window, at, &["/tmp/moon.png"]);
        let shown = carets(&mut window);
        let scale = window.cx.update(|window, _| window.scale_factor());
        assert_eq!(shown.len(), 1, "{shown:?}");
        assert!((shown[0].origin.x.0 / scale - f32::from(edge.x)).abs() < 1.);
        window.cx.simulate_event(FileDropEvent::Exited);
        window.settle();
    }
    let at = place(&mut window, OWNER, "prompt", 11);
    drop_at(&mut window, at, &["/tmp/moon.png"]);
    window.keys("enter");
    assert_eq!(
        window.log(),
        "|use [sun.png] [moon.png] by day</tmp/sun.png,/tmp/moon.png>"
    );
}

#[gpui_kit::test]
fn files_dropped_on_the_conversation_only_attach(cx: &mut TestAppContext) {
    let mut window = open(cx, CHAT);
    window.typed("look");
    let chat = window.bounds("agent-chat");
    let at = point(chat.center().x, chat.top() + px(20.));
    drop_at(&mut window, at, &["/tmp/sun.png"]);
    window.click("agent-chat-composer");
    window.keys("enter");
    assert_eq!(window.log(), "|look</tmp/sun.png>");
}

#[gpui_kit::test]
fn a_files_chip_takes_its_name_out_of_the_text(cx: &mut TestAppContext) {
    const OWNER: &str = "shell/agent-chat#test";
    let mut window = open(cx, CHAT);
    window.typed("use  by day");
    let at = place(&mut window, OWNER, "prompt", 4);
    drop_at(&mut window, at, &["/tmp/sun.png"]);
    let chip = window.bounds("agent-chat-file");
    window.click_at(point(chip.right() - px(16.), chip.center().y));
    let at = place(&mut window, OWNER, "prompt", 0);
    window.click_at(at);
    window.keys("enter");
    assert_eq!(window.log(), "|use by day<>");
}
