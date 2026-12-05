use {
    super::*,
    crate::{KeyAnswer, Pressed},
};

fn pressed(key: &str) -> Pressed<'_> {
    Pressed {
        key,
        text: None,
        ctrl: false,
        alt: false,
        shift: false,
        cmd: false,
    }
}

#[test]
fn a_key_named_in_once_takes_a_held_keys_repeats_silently() {
    let source = r#"return mod { view = function()
      return ui.column { keys = { enter = "decide", right = "next" }, once = { "enter" }, "card" } end }"#;
    let Ok(Node::Stack(column)) = view_of(source) else {
        panic!("no column");
    };
    let keys = &column.keys;
    let enter = pressed("enter");
    assert_eq!(
        keys.answer(None, &enter, true, false, false),
        KeyAnswer::SendOnce(&Data::from("decide"))
    );
    // Its repeats send nothing, and go no further.
    assert_eq!(
        keys.answer(None, &enter, true, false, true),
        KeyAnswer::Held
    );
    // A key not in `once` repeats as before.
    assert_eq!(
        keys.answer(None, &pressed("right"), true, false, true),
        KeyAnswer::Send(&Data::from("next"))
    );
    assert_eq!(
        keys.answer(None, &pressed("left"), true, false, true),
        KeyAnswer::Free
    );
    // Without knowing of repeats, every press sends.
    assert_eq!(
        keys.message(None, &enter, true, false),
        Some(&Data::from("decide"))
    );
}

#[test]
fn once_names_keys_its_element_takes() {
    for (once, said) in [
        (r#"{ "left" }"#, "`left` is not one of `keys`"),
        (r#"{ "hyper-k" }"#, "unknown modifier"),
        (r#""enter""#, "expected a list"),
    ] {
        let source = format!(
            r#"return mod {{ view = function()
              return ui.column {{ keys = {{ enter = "decide" }}, once = {once}, "card" }} end }}"#
        );
        let error = view_of(&source).unwrap_err();
        assert!(error.contains(said), "{once}: {error}");
        assert!(error.contains("once"), "{once}: {error}");
    }
}

#[test]
fn an_overlays_and_a_mods_keys_act_once_too() {
    // An overlay's may be a key that types text, as its keys may.
    let source = r#"return mod { view = function()
      return ui.overlay { open = true, keys = { t = "close" }, once = { "t" }, content = ui.text "sheet" } end }"#;
    let Ok(Node::Overlay(overlay)) = view_of(source) else {
        panic!("no overlay");
    };
    assert_eq!(
        overlay.keys.answer(None, &pressed("t"), true, false, true),
        KeyAnswer::Held
    );
    // A mod's own keys.
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"return mod {
          keys = { enter = "decide", ["secondary-k"] = "find" },
          once = { "enter" },
          view = function() return ui.text "shell" end,
        }"#,
    );
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let (_, keys) = workspace.mod_keys().next().expect("the shell's keys");
    assert_eq!(
        keys.answer(None, &pressed("enter"), true, false, true),
        KeyAnswer::Held
    );
}

#[test]
fn a_menu_item_may_run_once_per_press() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"return mod {
          menus = { { title = "Review", items = {
            { label = "Approve", msg = "approve", shortcut = "secondary-enter", once = true },
            { label = "Next", msg = "next", shortcut = "j" },
          } } },
          view = function() return ui.text "shell" end,
        }"#,
    );
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let once: Vec<bool> = workspace.menus()[0]
        .items
        .iter()
        .filter_map(|entry| match entry {
            crate::MenuEntry::Item(item) => Some(item.once),
            crate::MenuEntry::Separator => None,
        })
        .collect();
    assert_eq!(once, [true, false]);
}
