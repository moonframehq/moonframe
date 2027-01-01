use super::*;

#[test]
fn mod_state_outlives_the_workspace() {
    let dir = app(&[("counter", COUNTER)]);
    let memory = Memory::default();
    let mut workspace = Workspace::open_with(dir.path(), false, Some(Box::new(memory.clone())));
    workspace.send("counter", "counter", Data::from("add"));
    workspace.send("counter", "counter", Data::from("add"));
    let saved = memory.0.borrow().0.get("mod:counter").cloned();
    assert_eq!(
        saved,
        Some(Data::Map([("count".to_owned(), Data::Integer(2))].into()))
    );
    // A change saves once; an unchanged state is not saved again.
    let saves = memory.0.borrow().1;
    workspace.reload();
    assert_eq!(memory.0.borrow().1, saves);

    // A new workspace, as at the next launch, starts where the last one left off.
    drop(workspace);
    let workspace = Workspace::open_with(dir.path(), false, Some(Box::new(memory)));
    assert_eq!(panel_text(&workspace, "counter"), "count 2");
}

/// A mod that counts, shows the label it was mounted with, and starts from
/// its props' `start`.
pub(super) const TALLY: &str = r#"
return mod {
  init = function(previous, props)
    return previous or { count = props and props.start or 0 }
  end,
  update = function(state, msg)
    if msg == "add" then state.count += 1 end
  end,
  view = function(state, app, props)
    return ui.text(`{props and props.label or "?"} {state.count}`)
  end,
}
"#;

#[test]
fn a_mod_mounted_twice_keeps_two_states() {
    let dir = app(&[("tally", TALLY)]);
    write(
        dir.path(),
        "main.luau",
        r#"return mod { view = function()
            return ui.column {
              ui.mount { "tally", id = "a", props = { label = "A" } },
              ui.mount { "tally", id = "b", props = { label = "B", start = 10 } },
            }
        end }"#,
    );
    let mut workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    assert_eq!(instance_text(&workspace, "tally#a"), "A 0");
    assert_eq!(instance_text(&workspace, "tally#b"), "B 10");
    // A click inside an instance goes to that instance only.
    workspace.send("tally#a", "tally#a", Data::from("add"));
    assert_eq!(instance_text(&workspace, "tally#a"), "A 1");
    assert_eq!(instance_text(&workspace, "tally#b"), "B 10");
}

const CLICKER: &str = r#"
return component {
  title = "Clicker",
  example = { name = "demo" },
  init = function(previous, props) return previous or { clicks = 0 } end,
  update = function(state, msg, props)
    if msg == "click" then
      state.clicks += 1
      return state, { { to = "parent", msg = { clicked = props.name, clicks = state.clicks } } }
    elseif msg == "reset" then
      state.clicks = 0
    end
  end,
  build = function(props, state)
    return ui.button { `{props.name} {state.clicks}`, msg = "click" }
  end,
}
"#;

const USES_CLICKER: &str = r#"
local clicker = use "clicker"
return mod {
  init = function(previous) return previous or { heard = "" } end,
  update = function(state, msg)
    if type(msg) == "table" and msg.clicked then
      state.heard = `{msg.clicked} {msg.clicks}`
      if msg.clicks == 2 then
        return state, { { to = "clicker#one", msg = "reset" } }
      end
    end
  end,
  view = function(state)
    return ui.column {
      clicker { id = "one", name = "one" },
      clicker { id = "two", name = "two" },
      ui.text(state.heard),
    }
  end,
}
"#;

fn button_label(workspace: &Workspace, key: &str) -> String {
    match workspace.slot(key).and_then(crate::Slot::view) {
        Some(Node::Button(button)) => button.label.clone(),
        other => panic!("{key}: {other:?}"),
    }
}

#[test]
fn a_component_with_state_keeps_its_own_and_talks_to_its_parent() {
    let dir = app(&[("host", USES_CLICKER)]);
    write(dir.path(), "components/clicker.luau", CLICKER);
    let mut workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    // Each is the drawing mod's own, under its key.
    assert_eq!(button_label(&workspace, "host/clicker#one"), "one 0");
    assert_eq!(button_label(&workspace, "host/clicker#two"), "two 0");

    workspace.send("host/clicker#one", "host/clicker#one", Data::from("click"));
    assert_eq!(button_label(&workspace, "host/clicker#one"), "one 1");
    assert_eq!(button_label(&workspace, "host/clicker#two"), "two 0");
    // `to = "parent"` reached the mod that drew it.
    let Some(Node::Stack(column)) = workspace.slot("host").and_then(crate::Slot::view) else {
        panic!("no column");
    };
    assert!(matches!(&column.children[2], Node::Text(text) if text.text == "one 1"));

    // The parent reaches its instance by `clicker#one`, and it resets.
    workspace.send("host/clicker#one", "host/clicker#one", Data::from("click"));
    assert_eq!(button_label(&workspace, "host/clicker#one"), "one 0");
}

#[test]
fn an_instance_resumes_its_saved_state_when_drawn_again() {
    let dir = app(&[("tally", TALLY)]);
    // The shell draws the instance only while `shown`.
    write(
        dir.path(),
        "main.luau",
        r#"return mod {
          init = function(previous) return previous or { shown = true } end,
          update = function(state, msg) if msg == "flip" then state.shown = not state.shown end end,
          view = function(state)
            return ui.column { state.shown and ui.mount { "tally", id = "kept" } }
          end,
        }"#,
    );
    let memory = Memory::default();
    let mut workspace = Workspace::open_with(dir.path(), false, Some(Box::new(memory.clone())));
    workspace.send("tally#kept", "tally#kept", Data::from("add"));
    workspace.send("tally#kept", "tally#kept", Data::from("add"));
    assert!(memory.0.borrow().0.contains_key("mod:tally#kept"));

    // Hidden: the instance is dropped, its state kept.
    workspace.send(SHELL, SHELL, Data::from("flip"));
    assert!(workspace.slot("tally#kept").is_none());
    workspace.send(SHELL, SHELL, Data::from("flip"));
    assert_eq!(instance_text(&workspace, "tally#kept"), "? 2");

    // And across a restart.
    drop(workspace);
    let workspace = Workspace::open_with(dir.path(), false, Some(Box::new(memory)));
    assert_eq!(instance_text(&workspace, "tally#kept"), "? 2");
}

#[test]
fn a_window_started_from_another_goes_on_from_its_own_state() {
    let dir = app(&[("tally", TALLY)]);
    write(
        dir.path(),
        "main.luau",
        r#"return mod {
          init = function(previous) return previous or { shown = true } end,
          update = function(state, msg) if msg == "flip" then state.shown = not state.shown end end,
          view = function(state)
            return ui.column { state.shown and ui.mount { "tally", id = "kept" } }
          end,
        }"#,
    );
    let memory = Memory::default();
    let mut front = Workspace::open_with(dir.path(), false, Some(Box::new(memory.clone())));
    front.send("tally#kept", "tally#kept", Data::from("add"));
    let saves = memory.0.borrow().1;

    let every = Workspace::window_state_prefix("");
    let start = Box::new(
        front
            .handover()
            .or_saved(crate::Persist::states_with_prefix(&memory, &every)),
    );
    let mut other = Workspace::open_with(dir.path(), false, Some(start));
    assert_eq!(instance_text(&other, "tally#kept"), "? 1");
    other.send("tally#kept", "tally#kept", Data::from("add"));

    // Closed and opened again, it has what it came to there, not what it
    // started from.
    other.send(SHELL, SHELL, Data::from("flip"));
    assert!(other.slot("tally#kept").is_none());
    other.send(SHELL, SHELL, Data::from("flip"));
    assert_eq!(instance_text(&other, "tally#kept"), "? 2");

    // The front window and what it saves know nothing of it.
    assert_eq!(instance_text(&front, "tally#kept"), "? 1");
    assert_eq!(memory.0.borrow().1, saves);

    // One closed in the front window goes on from what it saved there.
    front.send(SHELL, SHELL, Data::from("flip"));
    let start = Box::new(
        front
            .handover()
            .or_saved(crate::Persist::states_with_prefix(&memory, &every)),
    );
    let mut other = Workspace::open_with(dir.path(), false, Some(start));
    assert!(other.slot("tally#kept").is_none());
    other.send(SHELL, SHELL, Data::from("flip"));
    assert_eq!(instance_text(&other, "tally#kept"), "? 1");

    // One that changes and closes while the saved states are read is handed
    // over as it was with the rest, not as last saved before.
    front.send(SHELL, SHELL, Data::from("flip"));
    let saved = crate::Persist::states_with_prefix(&memory, &every);
    front.send("tally#kept", "tally#kept", Data::from("add"));
    let start = front.handover();
    front.send(SHELL, SHELL, Data::from("flip"));
    let other = Workspace::open_with(dir.path(), false, Some(Box::new(start.or_saved(saved))));
    assert_eq!(instance_text(&other, "tally#kept"), "? 2");
}

#[test]
fn a_stateless_component_cannot_be_mounted_with_an_id() {
    let dir = app(&[]);
    write(
        dir.path(),
        "main.luau",
        r#"return mod { view = function()
            return ui.column { ui.mount { "nope", id = "x" } }
        end }"#,
    );
    let workspace = Workspace::open(dir.path(), false);
    let problems: Vec<String> = workspace
        .problems()
        .iter()
        .map(|(name, error)| format!("{name}: {error}"))
        .collect();
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("nope#x") && problem.contains("no mod named `nope`")),
        "{problems:?}"
    );
}

#[test]
fn a_previews_instances_stay_inside_the_preview() {
    // Sends everywhere it should not, when told to.
    let leaky = r#"return mod {
      update = function(state, msg)
        if msg == "go" then
          return state, {
            { to = "topic:leak", msg = true },
            { to = "tally#kept", msg = "add" },
            { to = "provider:files", msg = { open = "/" } },
          }
        end
      end,
      view = function() return ui.text "leaky" end,
    }"#;
    let dir = app(&[("tally", TALLY), ("leaky", leaky)]);
    write(
        dir.path(),
        "main.luau",
        r#"return mod { view = function() return ui.column { ui.mount { "tally", id = "kept" } } end }"#,
    );
    // A component whose preview mounts the same ids as the real app.
    write(
        dir.path(),
        "components/mounter.luau",
        r#"return component {
          example = { label = "x" },
          build = function(props)
            return ui.column { ui.mount { "tally", id = "kept" }, ui.mount { "leaky", id = "one" } }
          end,
        }"#,
    );
    let memory = Memory::default();
    let mut workspace = Workspace::open_with(dir.path(), false, Some(Box::new(memory.clone())));
    workspace.send("tally#kept", "tally#kept", Data::from("add"));
    assert_eq!(instance_text(&workspace, "tally#kept"), "? 1");
    // The preview's copy is its own, not the real instance.
    assert_eq!(instance_text(&workspace, "demo:mounter/tally#kept"), "? 0");

    workspace.send(
        "demo:mounter/leaky#one",
        "demo:mounter/leaky#one",
        Data::from("go"),
    );
    assert_eq!(
        instance_text(&workspace, "tally#kept"),
        "? 1",
        "the real instance heard it"
    );
    assert!(
        !memory.0.borrow().0.contains_key("topic:leak"),
        "the topic was published"
    );
    assert!(workspace.take_outbox().is_empty(), "a provider was sent to");
    assert!(
        !memory.0.borrow().0.keys().any(|key| key.contains("demo:")),
        "a preview's state was saved"
    );
}

#[test]
fn state_that_cannot_be_kept_says_so() {
    let dir = app(&[(
        "keeps",
        r#"return mod {
          init = function() return { callback = function() end } end,
          view = function() return ui.text "keeps" end,
        }"#,
    )]);
    let mut workspace = Workspace::open(dir.path(), false);
    workspace.reload();
    let error = workspace
        .slot("keeps")
        .unwrap()
        .error()
        .unwrap()
        .to_string();
    assert!(error.contains("not kept"), "{error}");
}

#[test]
fn failed_overlay_or_view_rollback_keeps_running_source_and_restored_state() {
    let dir = tempfile::tempdir().unwrap();
    let builtin = dir.path().join("builtin");
    let pkg = dir.path().join("pkg");
    let user = dir.path().join("user");
    fs::create_dir_all(&builtin).unwrap();
    fs::write(builtin.join("main.luau"), SHELL).unwrap();
    fs::create_dir_all(pkg.join("mods/devtools")).unwrap();
    let pkg_mod = pkg.join("mods/devtools/main.luau");
    fs::write(
        &pkg_mod,
        r#"return mod {
          region = "right",
          init = function(saved) return { n = if saved then saved.n else 0 } end,
          view = function(state) return ui.panel { ui.text("pkg:" .. tostring(state.n)) } end,
        }"#,
    )
    .unwrap();

    // 1. Persisted state survives a broken user overlay at first load and reaches pkg fallback.
    fs::create_dir_all(user.join("mods/devtools")).unwrap();
    let user_mod = user.join("mods/devtools/main.luau");
    fs::write(&user_mod, "return mod { broken syntax !!!").unwrap();
    let memory = Memory::default();
    memory.0.borrow_mut().0.insert(
        "mod:devtools".into(),
        Data::Map([("n".to_owned(), Data::Integer(42))].into()),
    );
    let roots = crate::Roots::with_packages(builtin.clone(), vec![pkg.clone()], Some(user.clone()));
    let mut workspace = Workspace::open_with(roots, false, Some(Box::new(memory)));
    assert_eq!(
        workspace.slot("devtools").unwrap().source(),
        Some(pkg_mod.as_path())
    );
    assert_eq!(panel_text(&workspace, "devtools"), "pkg:42");

    // 2. Broken user overlay on reload must NOT attribute user_mod as source of running pkg VM.
    workspace.reload();
    assert_eq!(
        workspace.slot("devtools").unwrap().source(),
        Some(pkg_mod.as_path())
    );

    // 3. User overlay that loads but fails in view() rolls back BOTH module and source.
    fs::write(
        &user_mod,
        r#"return mod {
          region = "right",
          view = function() error("boom in view") end,
        }"#,
    )
    .unwrap();
    workspace.reload();
    assert_eq!(
        workspace.slot("devtools").unwrap().source(),
        Some(pkg_mod.as_path())
    );
    assert_eq!(panel_text(&workspace, "devtools"), "pkg:42");
}

#[test]
fn slot_reload_state_machine_preserves_source_and_state_across_random_sequences() {
    let dir = tempfile::tempdir().unwrap();
    let builtin = dir.path().join("builtin");
    let pkg = dir.path().join("pkg");
    let user = dir.path().join("user");
    fs::create_dir_all(&builtin).unwrap();
    fs::write(builtin.join("main.luau"), SHELL).unwrap();
    fs::create_dir_all(pkg.join("mods/devtools")).unwrap();
    fs::create_dir_all(user.join("mods/devtools")).unwrap();
    let pkg_mod = pkg.join("mods/devtools/main.luau");
    let user_mod = user.join("mods/devtools/main.luau");

    let good = |tag: &str| {
        format!(
            r#"return mod {{
              region = "right",
              init = function(saved) return {{ n = if saved then saved.n else 0 }} end,
              view = function(state) return ui.panel {{ ui.text("{tag}:" .. tostring(state.n)) }} end,
            }}"#
        )
    };
    let bad_view = r#"return mod { region = "right", view = function() error("view boom") end }"#;
    let bad_syntax = "return mod { broken !!!";

    // Start with both broken while persisted state exists.
    fs::write(&pkg_mod, bad_syntax).unwrap();
    fs::write(&user_mod, bad_syntax).unwrap();
    let memory = Memory::default();
    memory.0.borrow_mut().0.insert(
        "mod:devtools".into(),
        Data::Map([("n".to_owned(), Data::Integer(7))].into()),
    );
    let roots = crate::Roots::with_packages(builtin, vec![pkg], Some(user));
    let mut workspace = Workspace::open_with(roots, false, Some(Box::new(memory)));

    // Deterministic LCG exploring 40 interleaved (user_kind, pkg_kind) transitions.
    let mut seed: u64 = 0x5EED_CAFE_1234;
    let mut next_u8 = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 56) as u8
    };
    let mut ever_loaded = false;
    for step in 0..40 {
        let user_mode = next_u8() % 4;
        let pkg_mode = next_u8() % 3;
        match user_mode {
            0 => {
                let _ = fs::remove_file(&user_mod);
            },
            1 => fs::write(&user_mod, good("user")).unwrap(),
            2 => fs::write(&user_mod, bad_view).unwrap(),
            _ => fs::write(&user_mod, bad_syntax).unwrap(),
        }
        match pkg_mode {
            0 => fs::write(&pkg_mod, good("pkg")).unwrap(),
            1 => fs::write(&pkg_mod, bad_view).unwrap(),
            _ => fs::write(&pkg_mod, bad_syntax).unwrap(),
        }
        workspace.reload();
        let slot = workspace.slot("devtools").unwrap();
        if let Some(Node::Panel(panel)) = slot.view()
            && let Some(Node::Text(text)) = panel.children.first()
        {
            ever_loaded = true;
            // Invariant 1: persisted state 7 was never lost across earlier failed reloads.
            assert!(
                text.text.ends_with(":7"),
                "step {step}: lost persisted state: {}",
                text.text
            );
            // Invariant 2: slot.source() ALWAYS matches the layer whose code actually rendered.
            if text.text.starts_with("user:") {
                assert_eq!(slot.source(), Some(user_mod.as_path()), "step {step}");
            } else if text.text.starts_with("pkg:") {
                assert_eq!(slot.source(), Some(pkg_mod.as_path()), "step {step}");
            }
        }
    }
    assert!(ever_loaded, "fuzzer must reach running states");
}
