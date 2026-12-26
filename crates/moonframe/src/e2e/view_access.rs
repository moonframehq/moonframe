//! `moonframe.view`'s acts in a window: a fill goes through the drawn
//! field, which shows it and sends its `change`, and a key on the field
//! sends what the field holds, as a person's typing would.

use {
    super::*,
    moonframe_core::{SHELL, ViewAct},
};

const FORM: &str = r##"
return mod {
	init = function()
		return { log = "" }
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.msg == "typed" then
			logged(state, "typed:" .. msg.value)
		elseif type(msg) == "table" and msg.msg == "go" then
			logged(state, "go:" .. msg.value)
		else
			logged(state, tostring(msg))
		end
	end,
	view = function(state)
		return shell(state, ui.column {
			ui.input { id = "q", placeholder = "Search", change = "typed", submit = "go" },
			ui.button { "Clear", msg = "clear" },
		})
	end,
}
"##;

impl Window<'_> {
    /// The ref of the first element of the shell's view with `role` and `name`.
    pub(super) fn reference(&mut self, role: &str, name: &str) -> String {
        let app = self.app.clone();
        self.cx.read_entity(&app, |app, cx| {
            let tree = app.read_view(SHELL, &|_| true, cx).unwrap();
            tree.nodes
                .iter()
                .find(|node| node.role == role && node.name == name)
                .unwrap_or_else(|| panic!("no {role} {name:?} in\n{}", tree.lines()))
                .reference
                .clone()
        })
    }

    pub(super) fn act(&mut self, reference: &str, act: ViewAct) {
        let app = self.app.clone();
        self.cx
            .update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.act_on_view(SHELL, &|_| true, reference, &act, window, cx)
                })
            })
            .unwrap();
        self.settle();
    }
}

#[gpui_kit::test]
fn a_fill_types_in_the_field_and_a_key_sends_what_it_holds(cx: &mut TestAppContext) {
    let mut window = open(cx, FORM);
    let field = window.reference("textbox", "Search");
    window.act(&field, ViewAct::Fill("pears".to_owned()));
    let app = window.app.clone();
    let shown = window
        .cx
        .read_entity(&app, |app, cx| app.inputs.text(SHELL, "q", cx));
    assert_eq!(shown.as_deref(), Some("pears"));
    // The tree shows what the field holds, which the mod never passed back.
    let app = window.app.clone();
    let lines = window.cx.read_entity(&app, |app, cx| {
        app.read_view(SHELL, &|_| true, cx).unwrap().lines()
    });
    assert!(
        lines.contains(r#"textbox "Search" value="pears""#),
        "{lines}"
    );
    assert_eq!(window.log(), "|typed:pears");
    window.act(&field, ViewAct::Press("enter".to_owned()));
    assert_eq!(window.log(), "|typed:pears|go:pears");
    let clear = window.reference("button", "Clear");
    window.act(&clear, ViewAct::Click);
    assert_eq!(window.log(), "|typed:pears|go:pears|clear");
}

#[gpui_kit::test]
fn a_named_click_follows_its_control_after_a_layout_change(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
        return mod {
            init = function() return {log=""} end,
            update = function(state,msg) logged(state,msg) end,
            view = function(state)
                return shell(state,ui.column {
                    ui.button {"Insert",msg="insert"},
                    if state.log ~= "" then ui.button {"Other",msg="wrong"} else nil,
                    ui.row {semantic={id="src/main.rs",action="file.pick"},msg="picked",ui.text "main.rs"},
                })
            end,
        }
    "#,
    );
    let file = window.reference("button", "main.rs");
    let insert = window.reference("button", "Insert");
    window.act(&insert, ViewAct::Click);
    assert_eq!(window.reference("button", "main.rs"), file);
    window.act(&file, ViewAct::Click);
    assert_eq!(window.log(), "|insert|picked");
}

#[gpui_kit::test]
fn reads_list_coverage_without_drawing_more_rows(cx: &mut TestAppContext) {
    let window = open(
        cx,
        r#"
        return mod { view=function()
            return ui.list {id="rows",count=10000,row_height=24,
                row=function(i) return ui.text(tostring(i)) end}
        end }
    "#,
    );
    window.cx.read_entity(&window.app, |app, cx| {
        let before = app.workspace.views_run();
        let view = app.read_view(SHELL, &|_| true, cx).unwrap();
        let rows = view
            .nodes
            .iter()
            .find_map(|node| node.list.as_deref())
            .unwrap();
        assert_eq!(rows.count, 10000);
        assert!(rows.built.len > 0 && rows.built.len < rows.count);
        assert_eq!(app.workspace.views_run(), before);
    });
}

#[cfg(any(feature = "acp", feature = "chat"))]
#[gpui_kit::test]
fn an_agent_uses_the_view_and_commands_a_mod_offers(cx: &mut TestAppContext) {
    let mut window = open(
        cx,
        r#"
        return mod {
            agents = {
                view = true,
                commands = { { name = "say", about = "Says it.", msg = "say", value = "what" } },
            },
            init = function() return {log=""} end,
            update = function(state,msg)
                logged(state, if type(msg) == "table" then `{msg.msg}:{msg.value}` else msg)
            end,
            view = function(state) return shell(state,ui.button {"Go",msg="go"}) end,
        }
    "#,
    );
    let go = window.reference("button", "Go");
    let app = window.app.clone();
    window.cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let (name, may) = app.agent_view(SHELL).unwrap();
            let reach = |owner: &str| may.contains(moonframe_core::agent_mod(owner));
            app.act_on_view(&name, &reach, &go, &ViewAct::Click, window, cx)
                .unwrap();
            app.run_for_agent(SHELL, "say", Some("hi"), false, cx)
                .unwrap();
            assert!(app.run_for_agent(SHELL, "quit", None, true, cx).is_err());
        })
    });
    window.settle();
    assert_eq!(window.log(), "|go|say:hi");
}
