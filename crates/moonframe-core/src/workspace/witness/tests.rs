use {
    super::*,
    crate::{Action, Node},
    std::{cell::RefCell, fs},
};

const SHELL_SOURCE: &str = r#"
    return mod {
        init = function() return { n = 0 }, { { to = "provider:git", msg = "started" } } end,
        update = function(state, msg)
            if msg == "add" then
                state.n += 1
                return state, { { to = "provider:git", msg = "push" } }
            end
        end,
        view = function(state, app)
            return ui.column {
                ui.text(tostring(state.n) .. " " .. (app.label or "none")),
                ui.mount "part",
            }
        end,
    }
"#;

const PART: &str = r#"
    return mod {
        init = function() return { word = "new" } end,
        update = function(state, msg) state.word = msg end,
        view = function(state) return ui.text(state.word) end,
    }
"#;

#[derive(Clone, Default)]
struct Kept(Rc<RefCell<BTreeMap<String, Data>>>);

impl Witness for Kept {
    fn host(&self, key: &str, value: Witnessed) {
        self.0
            .borrow_mut()
            .insert(format!("host {key}"), (*value).clone());
    }

    fn host_gone(&self, key: &str) {
        self.0.borrow_mut().remove(&format!("host {key}"));
    }

    fn state(&self, module: &str, state: &Data) {
        self.0
            .borrow_mut()
            .insert(format!("state {module}"), state.clone());
    }

    fn look(&self, look: &WitnessedLook) {
        self.0
            .borrow_mut()
            .insert("look".into(), Data::Bool(look.dark));
    }
}

fn app() -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("mods/part")).unwrap();
    fs::write(dir.path().join("main.luau"), SHELL_SOURCE).unwrap();
    fs::write(dir.path().join("mods/part/main.luau"), PART).unwrap();
    let ws = Workspace::open(dir.path(), false);
    (dir, ws)
}

fn drawn(ws: &Workspace) -> Vec<Option<Node>> {
    ws.listeners()
        .map(|(_, slot)| slot.view().cloned())
        .collect()
}

#[test]
fn a_replay_draws_what_was_witnessed() {
    let (dir, mut live) = app();
    let kept = Kept::default();
    live.witness(Box::new(kept.clone()));
    live.set_host("label", "seen".into());
    live.set_host("gone", "x".into());
    live.clear_host("gone", None);
    live.send("test", SHELL, "add".into());
    let part = live.instances.keys().next().cloned();
    let part = part.unwrap_or_else(|| "part".to_owned());
    live.send("test", &part, "changed".into());
    assert!(!kept.0.borrow().contains_key("host gone"));

    let mut shown = Workspace::open(dir.path(), false);
    shown.start_replay();
    for (key, value) in kept.0.borrow().iter() {
        if let Some(key) = key.strip_prefix("host ") {
            shown.replay_host(key, Some(value.clone()));
        } else if let Some(module) = key.strip_prefix("state ") {
            shown.replay_state(module, value.clone());
        }
    }
    shown.replay_settle();
    assert_eq!(drawn(&shown), drawn(&live));
}

#[test]
fn what_is_drawn_in_an_unsaved_mod_is_not_kept() {
    let (dir, _) = app();
    let open = |head: &str| {
        let shell = SHELL_SOURCE
            .replace("return mod {", head)
            .replace("ui.mount \"part\"", "ui.mount { \"part\", id = \"one\" }");
        fs::write(dir.path().join("main.luau"), shell).unwrap();
        Workspace::open(dir.path(), false)
    };
    let ws = open("return mod {");
    let part = ws.instances.keys().next().cloned().unwrap();
    assert!(ws.is_kept(SHELL) && ws.is_kept(&part));
    assert!(!ws.is_kept("nobody"));
    let ws = open("return mod { saved = false,");
    assert!(ws.instances.contains_key(&part));
    assert!(!ws.is_kept(SHELL) && !ws.is_kept(&part));
}

#[test]
fn nothing_in_a_replay_acts() {
    let (_dir, mut ws) = app();
    ws.start_replay();
    ws.replay_settle();
    let before = drawn(&ws);
    ws.send("test", SHELL, "add".into());
    let press = Action::Send {
        to: None,
        msg: "add".into(),
    };
    assert_eq!(ws.dispatch(SHELL, &press), None);
    let quit = Action::Command(crate::Command::Quit);
    assert_eq!(ws.dispatch(SHELL, &quit), None);
    ws.set_host("label", "new".into());
    assert!(!ws.has_outgoing());
    assert_eq!(ws.wanted_providers(), Some(BTreeSet::new()));
    // Only the host's value changed what it draws.
    assert_ne!(drawn(&ws), before);
    assert_eq!(
        ws.shell.module.as_ref().unwrap().state().unwrap().get("n"),
        Some(&Data::Integer(0))
    );
}

#[test]
fn nobody_hears_once_it_ended() {
    let (_dir, mut live) = app();
    let kept = Kept::default();
    live.witness(Box::new(kept.clone()));
    live.end_witness();
    let before = kept.0.borrow().clone();
    live.set_host("label", "after".into());
    live.send("test", SHELL, "add".into());
    assert_eq!(*kept.0.borrow(), before);
}

#[test]
fn only_the_shell_and_its_components_are_the_shells() {
    const DRAWS: &str = r#"
        local inner = use "inner"
        return component {
            init = function() return {} end,
            update = function(state) return state end,
            build = function() return inner { id = "in" } end,
        }
    "#;
    const INNER: &str = r#"
        return component {
            init = function() return {} end,
            update = function(state) return state end,
            build = function() return ui.text "in" end,
        }
    "#;
    let (dir, _) = app();
    fs::create_dir_all(dir.path().join("components")).unwrap();
    fs::write(dir.path().join("components/draws.luau"), DRAWS).unwrap();
    fs::write(dir.path().join("components/inner.luau"), INNER).unwrap();
    let part = format!("local draws = use \"draws\"\n{PART}").replace(
        "return ui.text(state.word)",
        "return draws { id = \"theirs\" }",
    );
    fs::write(dir.path().join("mods/part/main.luau"), part).unwrap();
    let shell = format!("local draws = use \"draws\"\n{SHELL_SOURCE}").replace(
        "ui.mount \"part\"",
        "ui.mount { \"part\", id = \"one\" }, draws { id = \"own\" }",
    );
    fs::write(dir.path().join("main.luau"), shell).unwrap();
    let ws = Workspace::open(dir.path(), false);
    let shells = |of: &str| {
        let keys: Vec<&String> = ws
            .instances
            .keys()
            .filter(|key| key.ends_with(of))
            .collect();
        assert!(!keys.is_empty(), "{of}: {:?}", ws.instances.keys());
        keys.iter().all(|key| ws.is_shells(key))
    };
    assert!(ws.is_shells(SHELL) && shells("#own"));
    // A mod it mounts is not, nor is what that draws, nor one that is not there.
    assert!(!shells("#one") && !shells("#theirs"));
    assert!(!ws.is_shells("part") && !ws.is_shells("nobody"));
}

#[test]
fn the_next_to_hear_is_told_of_what_went_meanwhile() {
    let (_dir, mut live) = app();
    let kept = Kept::default();
    live.set_host("label", "seen".into());
    live.set_host("stays", "x".into());
    live.witness(Box::new(kept.clone()));
    live.end_witness();
    live.clear_host("label", None);
    assert!(kept.0.borrow().contains_key("host label"));
    live.witness(Box::new(kept.clone()));
    assert!(!kept.0.borrow().contains_key("host label"));
    assert!(kept.0.borrow().contains_key("host stays"));
}

#[test]
fn what_an_unsaved_mod_draws_is_told_without_its_state() {
    let (dir, _) = app();
    let shell = SHELL_SOURCE
        .replace("return mod {", "return mod { saved = false,")
        .replace("ui.mount \"part\"", "ui.mount { \"part\", id = \"one\" }");
    fs::write(dir.path().join("main.luau"), shell).unwrap();
    let mut live = Workspace::open(dir.path(), false);
    let part = live.instances.keys().next().cloned().unwrap();
    let kept = Kept::default();
    live.witness(Box::new(kept.clone()));
    let told = |kept: &Kept| kept.0.borrow().get(&format!("state {part}")).cloned();
    assert_eq!(told(&kept), Some(Data::Nil));
    live.send("test", &part, "hunter2".into());
    assert!(format!("{:?}", drawn(&live)).contains("hunter2"));
    assert_eq!(told(&kept), Some(Data::Nil));
}
