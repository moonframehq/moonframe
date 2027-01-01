use {
    super::*,
    crate::{Acting, ViewAct},
};

const PAGE: &str = r#"
return mod {
  init = function() return { added = 0 } end,
  update = function(state, msg) if msg == "add" then state.added += 1 end end,
  view = function(state)
    return ui.column {
      ui.text { "Added " .. state.added },
      ui.button { "Add", msg = "add" },
      ui.row { msg = "open-row", ui.text "Row one", ui.badge "new" },
      ui.input { id = "q", placeholder = "Search", change = "typed", submit = "go", keys = { up = "recall" } },
      ui.mount { "counter", id = "c" },
      ui.popover { open = true, dismiss = "close",
        content = ui.column { ui.item { "Apple", msg = "pick-apple" }, ui.item { "Pear", msg = "pick-pear" } },
        ui.button { "Fruit", msg = "toggle" },
      },
    }
  end,
}"#;

const COUNTER: &str = r#"
return mod {
  init = function() return { n = 0 } end,
  update = function(state, msg) if msg == "inc" then state.n += 1 end end,
  view = function(state) return ui.button { "Count " .. state.n, msg = "inc" } end,
}"#;

/// Reaches every mod, as the app's own providers do.
fn anyone(_: &str) -> bool {
    true
}

/// No field drawn: each shows its `value`.
fn no_live(_: &str, _: &str) -> Option<String> {
    None
}

fn page() -> (tempfile::TempDir, Workspace) {
    let dir = app(&[("page", PAGE), ("counter", COUNTER)]);
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    (dir, workspace)
}

/// The ref of the first element with `role` and `name`.
fn find(workspace: &Workspace, role: &str, name: &str) -> String {
    let tree = workspace.view_tree("page", &anyone, &no_live).unwrap();
    tree.nodes
        .iter()
        .find(|node| node.role == role && node.name == name)
        .unwrap_or_else(|| panic!("no {role} {name:?} in\n{}", tree.lines()))
        .reference
        .clone()
}

#[test]
fn a_view_reads_as_roles_and_names_through_its_components() {
    let (_dir, workspace) = page();
    let lines = workspace
        .view_tree("page", &anyone, &no_live)
        .unwrap()
        .lines();
    for line in [
        r#"text "Added 0""#,
        r#"button "Add""#,
        r#"button "Row one new""#,
        r#"textbox "Search" value="""#,
        r#"button "Count 0""#,
        "popover",
        r#"  item "Pear""#,
    ] {
        assert!(lines.contains(line), "{line} in\n{lines}");
    }
    // The row's text names it, and is not listed again.
    assert!(!lines.contains(r#"text "Row one""#), "{lines}");
    assert!(
        workspace
            .view_tree("nobody", &anyone, &no_live)
            .unwrap_err()
            .contains("no mod named")
    );
}

#[test]
fn acting_sends_what_a_persons_act_would() {
    let (_dir, mut workspace) = page();
    let add = find(&workspace, "button", "Add");
    let Ok(Acting::Send { owner, action }) =
        workspace.view_act("page", &anyone, &add, &ViewAct::Click)
    else {
        panic!("a click on Add sends");
    };
    assert_eq!(owner, "page");
    workspace.dispatch(&owner, &action);
    assert!(
        workspace
            .view_tree("page", &anyone, &no_live)
            .unwrap()
            .lines()
            .contains(r#""Added 1""#)
    );

    // A component's own button goes from the component.
    let count = find(&workspace, "button", "Count 0");
    let Ok(Acting::Send { owner, action }) =
        workspace.view_act("page", &anyone, &count, &ViewAct::Click)
    else {
        panic!("a click on the counter sends");
    };
    assert_eq!(owner, "counter#c");
    workspace.dispatch(&owner, &action);
    find(&workspace, "button", "Count 1");

    let field = find(&workspace, "textbox", "Search");
    assert_eq!(
        workspace.view_act("page", &anyone, &field, &ViewAct::Fill("pears".into())),
        Ok(Acting::Fill {
            owner: "page".into(),
            id: Some("q".into()),
            to: None,
            change: Some(Data::from("typed")),
            text: "pears".into(),
        })
    );
    for (key, msg) in [("enter", "go"), ("up", "recall")] {
        let Ok(Acting::FieldKey { msg: sent, .. }) =
            workspace.view_act("page", &anyone, &field, &ViewAct::Press(key.into()))
        else {
            panic!("{key} on the field sends");
        };
        assert_eq!(sent, Some(Data::from(msg)));
    }

    // Escape inside the open popover dismisses it; an option is chosen by name.
    let pear = find(&workspace, "item", "Pear");
    let sends = |reference: &str, act: ViewAct| match workspace
        .view_act("page", &anyone, reference, &act)
    {
        Ok(Acting::Send {
            action: Action::Send { msg, .. },
            ..
        }) => msg,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        sends(&pear, ViewAct::Press("escape".into())),
        Data::from("close")
    );
    let popover = find(&workspace, "popover", "");
    assert_eq!(
        sends(&popover, ViewAct::Select("pear".into())),
        Data::from("pick-pear")
    );
    assert_eq!(
        sends(&popover, ViewAct::Select("App".into())),
        Data::from("pick-apple")
    );
}

#[test]
fn an_act_that_cannot_be_says_why() {
    let (_dir, workspace) = page();
    let add = find(&workspace, "button", "Add");
    let field = find(&workspace, "textbox", "Search");
    let popover = find(&workspace, "popover", "");
    for (reference, act, problem) in [
        ("e9.9", ViewAct::Click, "no element `e9.9`"),
        ("nine", ViewAct::Click, "no element ref"),
        (add.as_str(), ViewAct::Fill("x".into()), "only a text field"),
        (
            field.as_str(),
            ViewAct::Press("f9".into()),
            "nothing there takes `f9`",
        ),
        (
            popover.as_str(),
            ViewAct::Select("plum".into()),
            "no one option named",
        ),
        ("e", ViewAct::Click, "nothing happens"),
    ] {
        let error = workspace
            .view_act("page", &anyone, reference, &act)
            .unwrap_err();
        assert!(error.contains(problem), "{reference} {act:?}: {error}");
    }
}

#[test]
fn a_read_stays_within_the_mods_it_may_reach() {
    let (_dir, workspace) = page();
    // Only the page itself: its mounted counter is out of reach.
    let own = |name: &str| name == "page";
    let tree = workspace.view_tree("page", &own, &no_live).unwrap();
    assert!(tree.lines().contains(r#"button "Add""#));
    assert!(!tree.lines().contains("Count"), "{}", tree.lines());
    assert!(!tree.owners.contains("counter#c"));
    let count = find(&workspace, "button", "Count 0");
    let error = workspace
        .view_act("page", &own, &count, &ViewAct::Click)
        .unwrap_err();
    assert!(error.contains("no element"), "{error}");
    let refused = workspace
        .view_tree("counter#c", &own, &no_live)
        .unwrap_err();
    assert!(refused.contains("out of reach"), "{refused}");
    // Everything it read is named, for its problems.
    let all = workspace.view_tree("page", &anyone, &no_live).unwrap();
    assert!(all.owners.contains("counter#c") && all.owners.contains("page"));
}

#[test]
fn a_mod_that_mounts_itself_is_read_once() {
    let looping = r#"return mod { view = function()
        return ui.column { ui.text "loop", ui.mount "loop", ui.mount "loop" }
    end }"#;
    let dir = app(&[("loop", looping)]);
    let workspace = Workspace::open(dir.path(), false);
    let tree = workspace.view_tree("loop", &anyone, &no_live).unwrap();
    assert_eq!(tree.nodes.len(), 1, "{}", tree.lines());
}

#[test]
fn a_fields_live_text_shows_over_its_value_and_a_disabled_field_takes_no_key() {
    let form = r#"return mod { view = function()
        return ui.column {
          ui.input { id = "q", placeholder = "Search", value = "old" },
          ui.input { id = "off", placeholder = "Off", disabled = true, submit = "go" },
          ui.input { placeholder = "Bare" },
        }
    end }"#;
    let dir = app(&[("form", form)]);
    let workspace = Workspace::open(dir.path(), false);
    let live = |owner: &str, id: &str| (owner == "form" && id == "q").then(|| "typed".to_owned());
    let lines = workspace.view_tree("form", &anyone, &live).unwrap().lines();
    assert!(
        lines.contains(r#"textbox "Search" value="typed""#),
        "{lines}"
    );
    let tree = workspace.view_tree("form", &anyone, &no_live).unwrap();
    let reference = |name: &str| {
        tree.nodes
            .iter()
            .find(|node| node.name == name)
            .unwrap()
            .reference
            .clone()
    };
    let error = workspace
        .view_act(
            "form",
            &anyone,
            &reference("Off"),
            &ViewAct::Press("enter".into()),
        )
        .unwrap_err();
    assert!(error.contains("disabled"), "{error}");
    let error = workspace
        .view_act(
            "form",
            &anyone,
            &reference("Bare"),
            &ViewAct::Fill("x".into()),
        )
        .unwrap_err();
    assert!(error.contains("no `id` and no `change`"), "{error}");
}

#[test]
fn an_open_layer_takes_a_key_before_its_field_and_an_address_bar_goes_on_enter() {
    let dialog = r#"return mod { view = function()
        return ui.column {
          ui.overlay { open = true, keys = { enter = "confirm" },
            content = ui.column { ui.input { id = "name", placeholder = "Name", submit = "named" } } },
          ui.input { id = "address", placeholder = "Address", browser = "docs" },
        }
    end }"#;
    let dir = app(&[("dialog", dialog)]);
    let workspace = Workspace::open(dir.path(), false);
    let tree = workspace.view_tree("dialog", &anyone, &no_live).unwrap();
    let reference = |name: &str| {
        tree.nodes
            .iter()
            .find(|node| node.name == name)
            .unwrap_or_else(|| panic!("no {name} in\n{}", tree.lines()))
            .reference
            .clone()
    };
    let enter = ViewAct::Press("enter".into());
    match workspace.view_act("dialog", &anyone, &reference("Name"), &enter) {
        Ok(Acting::Send {
            action: Action::Send { msg, .. },
            ..
        }) => {
            assert_eq!(msg, Data::from("confirm"));
        },
        other => panic!("{other:?}"),
    }
    match workspace.view_act("dialog", &anyone, &reference("Address"), &enter) {
        Ok(Acting::FieldKey {
            msg: None,
            browser: Some(browser),
            ..
        }) => {
            assert_eq!(browser, "docs");
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_shortcut_field_records_the_key_and_a_copy_button_copies() {
    let controls = r#"return mod { view = function()
        return ui.column {
          ui.input { id = "shortcut", placeholder = "Shortcut", capture = "recorded" },
          ui.button { "Copy code", copy = "ABCD-1234" },
          ui.button { "Copy and close", copy = "link", msg = "close" },
        }
    end }"#;
    let dir = app(&[("controls", controls)]);
    let workspace = Workspace::open(dir.path(), false);
    let tree = workspace.view_tree("controls", &anyone, &no_live).unwrap();
    let reference = |name: &str| {
        tree.nodes
            .iter()
            .find(|node| node.name == name)
            .unwrap_or_else(|| panic!("no {name} in\n{}", tree.lines()))
            .reference
            .clone()
    };
    let act =
        |name: &str, act: ViewAct| workspace.view_act("controls", &anyone, &reference(name), &act);
    match act("Shortcut", ViewAct::Press("cmd-shift-k".into())) {
        Ok(Acting::Send {
            action:
                Action::Send {
                    msg: Data::Map(msg),
                    ..
                },
            ..
        }) => {
            assert_eq!(msg.get("msg"), Some(&Data::from("recorded")));
            assert_eq!(msg.get("keys"), Some(&Data::from("shift-cmd-k")));
        },
        other => panic!("{other:?}"),
    }
    let lone = act("Shortcut", ViewAct::Press("a".into())).unwrap_err();
    assert!(lone.contains("no shortcut"), "{lone}");
    assert_eq!(
        act("Copy code", ViewAct::Click),
        Ok(Acting::Copy {
            owner: "controls".into(),
            text: "ABCD-1234".into(),
            then: None
        })
    );
    match act("Copy and close", ViewAct::Click) {
        Ok(Acting::Copy {
            text,
            then: Some(Action::Send { msg, .. }),
            ..
        }) => {
            assert_eq!((text.as_str(), msg), ("link", Data::from("close")));
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_view_too_large_to_read_whole_asks_rather_than_miss_a_question() {
    // More than one read visits, in mods that each draw what one may.
    let page = r#"return mod { view = function()
        local mounts = {}
        for i = 1, 60 do mounts[i] = ui.mount { "large", id = `m{i}` } end
        return ui.column {
          ui.popover { open = true, content = ui.column {
              ui.item { "Spend", msg = "spend", asks = "Pay 3?" }, ui.item { "Keep", msg = "keep" } },
              ui.button { "More", msg = "more" } },
          ui.column(mounts),
        }
    end }"#;
    let large = r#"return mod { view = function()
        local cells = {}
        for i = 1, 1000 do cells[i] = ui.spacer() end
        return ui.row(cells)
    end }"#;
    let dir = app(&[("page", page), ("large", large)]);
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let popover = find(&workspace, "popover", "");
    let asks = |option: &str| {
        let act = ViewAct::Select(option.into());
        let target = workspace.view_target("page", &anyone, &popover, &act);
        let target = target.unwrap();
        (target.asks, target.yes)
    };
    assert_eq!(asks("Spend"), (Some("Pay 3?".into()), Some("Spend".into())));
    assert_eq!(asks("Keep"), (Some("Let the agent do this?".into()), None));
}

#[test]
fn an_acts_target_is_the_drawn_node_and_says_what_to_ask_first() {
    let page = r#"return mod { view = function()
        return ui.column {
          ui.button { "Wipe", msg = "wipe", asks = "Delete everything?" },
          ui.button { "Wipe named", msg = "wipe", to = "page" },
          ui.button { "Wipe elsewhere", msg = "wipe", to = "other" },
          ui.row { msg = "send", asks = "Send it?", ui.text "Send" },
          ui.overlay { open = true, keys = { x = "wipe", a = "archive" }, content = ui.column {
              ui.button { "Keep", msg = "keep" } } },
          ui.input { id = "q", placeholder = "Search", change = "typed" },
          ui.input { id = "to", placeholder = "To", value = "Ana", submit = { pay = true }, change = "typing" },
          ui.button { "Pay", msg = { pay = true, value = "Bob" }, asks = "Pay them?" },
          ui.input { id = "code", placeholder = "Code", submit = "redeem" },
          ui.button { "Redeem", msg = { msg = "redeem", value = "x" }, asks = "Redeem it?" },
          ui.button { "Copy key", copy = "secret", asks = "Copy the key?" },
          ui.button { "Same key", copy = "secret", msg = "copied" },
          ui.button { "Copy name", copy = "name" },
          ui.popover { open = false, content = ui.item { "Archive", msg = "archive", asks = "Archive it?" },
              ui.button { "Menu", msg = "menu" } },
          ui.popover { open = true, content = ui.column {
              ui.item { "Spend", msg = "spend", asks = "Pay 3?" } }, ui.button { "More", msg = "more" } },
        }
    end }"#;
    let dir = app(&[("page", page)]);
    let workspace = Workspace::open(dir.path(), false);
    let target = |role: &str, name: &str, act: ViewAct| {
        let reference = find(&workspace, role, name);
        workspace
            .view_target("page", &anyone, &reference, &act)
            .unwrap()
    };
    let asks = |role, name, act| target(role, name, act).asks;
    assert_eq!(
        asks("button", "Wipe", ViewAct::Click).as_deref(),
        Some("Delete everything?")
    );
    assert_eq!(
        asks("button", "Send", ViewAct::Click).as_deref(),
        Some("Send it?")
    );
    // The button that agrees says what the control does, whatever leads there.
    let yes = |act| target("button", "Keep", act).yes;
    assert_eq!(yes(ViewAct::Press("x".into())).as_deref(), Some("Wipe"));
    assert_eq!(yes(ViewAct::Click), None);
    assert_eq!(asks("button", "Keep", ViewAct::Click), None);
    // Another way to the same message asks the same.
    assert_eq!(
        asks("button", "Keep", ViewAct::Press("x".into())).as_deref(),
        Some("Delete everything?")
    );
    // Also when its control is in a closed menu.
    assert_eq!(
        asks("button", "Keep", ViewAct::Press("a".into())).as_deref(),
        Some("Archive it?")
    );
    assert_eq!(
        asks("popover", "", ViewAct::Select("Spend".into())).as_deref(),
        Some("Pay 3?")
    );
    assert_eq!(asks("textbox", "Search", ViewAct::Fill("a".into())), None);
    // A field that sends what a control does asks the same, whatever it holds.
    let enter = |name| asks("textbox", name, ViewAct::Press("enter".into()));
    assert_eq!(enter("To").as_deref(), Some("Pay them?"));
    assert_eq!(enter("Code").as_deref(), Some("Redeem it?"));
    assert_eq!(asks("textbox", "To", ViewAct::Fill("Eve".into())), None);
    // What only copies asks too, and another control that copies the same.
    for name in ["Copy key", "Same key"] {
        assert_eq!(
            asks("button", name, ViewAct::Click).as_deref(),
            Some("Copy the key?"),
            "{name}"
        );
    }
    assert_eq!(asks("button", "Copy name", ViewAct::Click), None);

    // However the mod that hears it is named.
    assert_eq!(
        asks("button", "Wipe named", ViewAct::Click).as_deref(),
        Some("Delete everything?")
    );
    assert_eq!(asks("button", "Wipe elsewhere", ViewAct::Click), None);

    let keep = target("button", "Keep", ViewAct::Click);
    assert!(matches!(keep.node, Node::Button(button) if button.label == "Keep"));
    let spend = target("popover", "", ViewAct::Select("Spend".into()));
    assert!(matches!(spend.node, Node::Item(_)));
    let root = workspace.slot("page").and_then(|slot| slot.view()).unwrap();
    assert!(std::ptr::eq(keep.root, root));
}
