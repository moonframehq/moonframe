//! A password field: the mod hears what is typed, the clipboard never does.

use super::*;

/// A field, plain or secret, that logs what is typed.
fn sign_in(secret: bool) -> String {
    format!(
        r##"
return mod {{
	init = function()
		return {{ log = "" }}
	end,
	update = function(state, msg)
		logged(state, `typed {{msg.value}}`)
	end,
	view = function(state)
		return shell(state, ui.input {{ id = "password", secret = {secret}, focus = true, change = "typed" }})
	end,
}}
"##
    )
}

/// Select all, then copy: ⌘ on macOS, Ctrl elsewhere.
const COPY_ALL: &str = if cfg!(target_os = "macos") {
    "cmd-a cmd-c"
} else {
    "ctrl-a ctrl-c"
};

/// Types into the field, copies all of it, and says what the clipboard
/// then holds.
fn copied(cx: &mut TestAppContext, secret: bool) -> String {
    let mut window = open(cx, &sign_in(secret));
    window.typed("hunter2");
    assert!(window.log().ends_with("|typed hunter2"), "{}", window.log());
    window
        .cx
        .write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".to_owned()));
    window.keys(COPY_ALL);
    window
        .cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default()
}

#[gpui_kit::test]
fn a_plain_field_copies_what_is_typed(cx: &mut TestAppContext) {
    assert_eq!(copied(cx, false), "hunter2");
}

#[gpui_kit::test]
fn a_secret_field_sends_its_text_but_never_copies_it(cx: &mut TestAppContext) {
    let copied = copied(cx, true);
    assert!(!copied.contains("hunter2"), "{copied}");
}

#[gpui_kit::test]
fn accessibility_follows_the_same_editor_across_mask_changes(cx: &mut TestAppContext) {
    let mut w = open(
        cx,
        r#"
return mod {
    init = function() return { log = "", text = "" } end,
    update = function(state, msg) state.text = msg.value end,
    view = function(state)
        return shell(state, ui.input {
            id = "field", focus = true, change = "advance",
            secret = state.text == "examplehidden",
            placeholder = if state.text == "" then nil elseif state.text == "example" then "Search" else "Key",
        })
    end,
}
"#,
    );
    w.cx.simulate_accessibility_activation();
    w.settle();
    for (input, role, label, value) in [
        ("", "TextInput", "", ""),
        ("example", "TextInput", "Search", "example"),
        ("hidden", "PasswordInput", "Key", ""),
        ("again", "TextInput", "Key", "examplehiddenagain"),
    ] {
        if !input.is_empty() {
            w.typed(input);
        }
        w.cx.update(|win, _| {
            let raw = win.debug_a11y_tree_json().unwrap();
            if role == "PasswordInput" {
                assert!(!raw.contains("hidden") && !raw.contains("example"));
            }
            let tree: serde_json::Value = serde_json::from_str(&raw).unwrap();
            let mut fields = tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .map(|node| &node["aria"])
                .filter(|aria| {
                    matches!(aria["role"].as_str(), Some("TextInput" | "PasswordInput"))
                });
            let field = fields.next().expect("one accessible editor");
            assert!(fields.next().is_none());
            assert_eq!(field["role"], role);
            assert_eq!(field["label"].as_str().unwrap_or_default(), label);
            assert_eq!(
                field["value"].as_str().unwrap_or_default(),
                value,
                "{field}"
            );
        });
    }
}

#[gpui_kit::test]
fn multiline_input_exposes_accessible_role_name_value_and_focus(cx: &mut TestAppContext) {
    let mut w = open(
        cx,
        r#"
return mod {
    init = function() return { log = "", draft = "" } end,
    update = function(state, msg) state.draft = msg.value end,
    view = function(state)
        return shell(state, ui.input {
            id = "draft",
            multiline = true,
            focus = true,
            change = "draft",
            placeholder = "Write a reply",
        })
    end,
}
"#,
    );
    w.cx.simulate_accessibility_activation();
    w.settle();
    w.typed("bc");
    w.cx.update(|win, _| {
        let raw = win.debug_a11y_tree_json().unwrap();
        let tree: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let focused_key = tree["gpui_focus"].as_str().expect("focused a11y node");
        let focused = &tree["nodes"][focused_key]["aria"];
        assert_eq!(focused["role"], "MultilineTextInput", "{focused}");
        assert_eq!(focused["label"], "Write a reply", "{focused}");
        assert_eq!(focused["value"], "bc", "{focused}");
    });
}

/// What a recording keeps of `hunter2` typed in a field with `props`: while it
/// records, and what one that begins (or goes on) after that is told.
#[cfg(all(feature = "replay", target_os = "macos"))]
fn recorded(cx: &mut TestAppContext, props: &str) -> [Vec<String>; 2] {
    let source = format!(
        r#"
return mod {{
    init = function() return {{ log = "" }} end,
    update = function(state) return state end,
    view = function(state)
        return shell(state, ui.input {{ id = "field", focus = true, change = "typed", {props} }})
    end,
}}
"#
    );
    let mut w = open(cx, &source);
    let window = w.cx.update(|window, _| window.window_handle().window_id());
    let typed = crate::replay::tests::typed_in(window, || w.typed("hunter2"));
    let held = crate::replay::tests::typed_in(window, || {
        w.app.update(w.cx, |app, cx| {
            app.tell_all(cx);
            app.workspace.end_witness();
        });
    });
    [typed, held]
}

#[cfg(all(feature = "replay", target_os = "macos"))]
#[gpui_kit::test]
fn a_recording_keeps_no_secret_or_private_field(cx: &mut TestAppContext) {
    let [typed, held] = recorded(cx, "multiline = true");
    assert_eq!(typed.last().map(String::as_str), Some("hunter2"));
    assert_eq!(held, ["hunter2"]);
    for props in ["secret = true", "private = true, multiline = true"] {
        let kept = recorded(cx, props).concat();
        assert_eq!(kept, Vec::<String>::new(), "{props}");
    }
}
