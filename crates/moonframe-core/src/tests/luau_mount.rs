//! `ui.luau` in a workspace: the trust gate, the component's controls, and
//! what it sends its mod.

use {
    super::*,
    crate::{LuauMount, luau_mount::Shown, source_hash},
    std::time::{Duration, Instant},
};

const COMPONENT: &str = r#"
return mod {
  init = function() return { n = 0 } end,
  update = function(state, msg)
    if msg == "add" then state.n += 1 end
    if msg == "pick" then return state, { send "parent" { n = state.n } } end
    return state
  end,
  view = function(state) return ui.text("n=" .. state.n) end,
}
"#;

/// A host mod drawing [`COMPONENT`]; `keys` add to its `ui.luau`.
fn host(keys: &str) -> String {
    format!(
        r#"
local SOURCE = [==[{COMPONENT}]==]
return mod {{
  init = function() return {{ picked = "none", hash = "none" }} end,
  update = function(state, msg)
    if msg.kind == "picked" then state.picked = tostring(msg.data.n) .. (if msg.person then "p" else "") end
    if msg.kind == "ran" then state.hash = msg.hash end
    if msg == "poke" then return state, {{ send "host/luau:c" "add" }} end
    if msg == "nudge" then return state, {{ send "luau:c" "add" }} end
    if msg == "ask" then return state, {{ send "luau:c" "pick" }} end
    return state
  end,
  view = function(state)
    return ui.column {{
      ui.text {{ "picked " .. state.picked .. " ran " .. state.hash }},
      ui.luau {{ id = "c", source = SOURCE, run = {{ kind = "ran" }}, send = {{ kind = "picked" }} {keys} }},
    }}
  end,
}}
"#
    )
}

/// The host's text and its `ui.luau`.
fn parts(workspace: &Workspace) -> (String, LuauMount) {
    let Some(Node::Stack(column)) = workspace.slot("host").unwrap().view() else {
        panic!("no column: {:?}", workspace.slot("host").unwrap().error());
    };
    let (Node::Text(text), Node::Luau(mount)) = (&column.children[0], &column.children[1]) else {
        panic!("unexpected {:?}", column.children);
    };
    (text.text.clone(), mount.clone())
}

/// Polls until `done` holds, as the app does when the worker wakes it.
fn settle(workspace: &mut Workspace, done: impl Fn(&Workspace) -> bool) {
    let started = Instant::now();
    loop {
        workspace.luau_after_frame();
        workspace.luau_poll();
        if done(workspace) {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the worker never answered: {}",
            shows(workspace)
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn shows(workspace: &Workspace) -> String {
    let (_, mount) = parts(workspace);
    match workspace.luau("host", &mount) {
        Shown::Drawn {
            tree: Node::Text(text),
            ..
        } => text.text.clone(),
        other => format!("{other:?}"),
    }
}

#[test]
fn an_untrusted_source_shows_as_code_until_run_and_the_mod_hears_its_hash() {
    let dir = app(&[("host", &host(""))]);
    let mut workspace = Workspace::open(dir.path(), false);
    let (_, mount) = parts(&workspace);
    assert_eq!(mount.hash, source_hash(&mount.source));
    assert!(!mount.runs);
    assert_eq!(workspace.luau("host", &mount), Shown::Code);
    assert!(!workspace.luau_after_frame(), "code loads nothing");
    workspace.luau_run("host", &mount);
    let (text, _) = parts(&workspace);
    assert_eq!(text, format!("picked none ran {}", mount.hash));
    assert_eq!(workspace.luau("host", &mount), Shown::Starting);
    settle(&mut workspace, |workspace| shows(workspace) == "n=0");
    // Another mod drawing the same source still asks.
    assert_eq!(workspace.luau("other", &mount), Shown::Code);
}

#[test]
fn an_approved_hash_runs_and_its_controls_reach_only_the_component() {
    // A long string drops the newline right after its `[==[`.
    let hash = source_hash(&COMPONENT[1..]);
    let dir = app(&[("host", &host(&format!(r#", approved = {{ "{hash}" }}"#)))]);
    let mut workspace = Workspace::open(dir.path(), false);
    let (_, mount) = parts(&workspace);
    assert!(mount.runs);
    assert_eq!(workspace.luau("host", &mount), Shown::Starting);
    settle(&mut workspace, |workspace| shows(workspace) == "n=0");
    let key = "host/luau:c";
    let send = |to: Option<&str>, msg: &str| Action::Send {
        to: to.map(str::to_owned),
        msg: msg.into(),
    };
    workspace.dispatch(key, &send(None, "add"));
    settle(&mut workspace, |workspace| shows(workspace) == "n=1");
    // A control aimed at another mod, or an app command, goes nowhere.
    workspace.dispatch(key, &send(Some("host"), "add"));
    assert_eq!(
        workspace.dispatch(key, &Action::Command(Command::Quit)),
        None
    );
    // What a control the person used made it send comes with `person`.
    workspace.dispatch(key, &send(None, "pick"));
    settle(&mut workspace, |workspace| {
        parts(workspace).0.starts_with("picked 1p ")
    });
    // The host may message it; another mod may not.
    workspace.send("shell", key, "add".into());
    workspace.send("host", key, "add".into());
    settle(&mut workspace, |workspace| shows(workspace) == "n=2");
    // And a send it returns from its update reaches it too.
    workspace.send("host", "host", "poke".into());
    settle(&mut workspace, |workspace| shows(workspace) == "n=3");
    // `luau:c` is the one it drew, by its id.
    workspace.send("host", "host", "nudge".into());
    settle(&mut workspace, |workspace| shows(workspace) == "n=4");
    // What its mod's message made it send comes without.
    workspace.send("host", "host", "ask".into());
    settle(&mut workspace, |workspace| {
        parts(workspace).0.starts_with("picked 4 ")
    });
}

#[test]
fn a_component_shown_on_frames_without_loads_stays_the_most_recent() {
    let dir = app(&[("host", &host(", trusted = true"))]);
    let mut workspace = Workspace::open(dir.path(), false);
    let (_, mount) = parts(&workspace);
    workspace.luau("host", &mount);
    settle(&mut workspace, |workspace| shows(workspace) == "n=0");
    workspace.dispatch("host/luau:c", &Action::Send {
        to: None,
        msg: "add".into(),
    });
    settle(&mut workspace, |workspace| shows(workspace) == "n=1");
    // 63 hidden components fill the slots, each shown once and then not;
    // the host's stays shown on every frame after, with nothing to load.
    // They fail to load, so none runs on the worker other tests share.
    let broken = LuauMount {
        source: "return 1".into(),
        hash: source_hash("return 1"),
        ..mount.clone()
    };
    for id in 0..63 {
        let other = LuauMount {
            id: format!("hidden{id}"),
            ..broken.clone()
        };
        workspace.luau("other", &other);
        workspace.luau_after_frame();
        workspace.luau("host", &mount);
        assert!(!workspace.luau_after_frame());
    }
    // A 65th forgets the one shown longest ago, a hidden one.
    workspace.luau("other", &LuauMount {
        id: "new".to_owned(),
        ..broken
    });
    workspace.luau_after_frame();
    assert_eq!(
        shows(&workspace),
        "n=1",
        "the shown component kept its state"
    );
}

#[test]
fn a_trusted_source_runs_and_a_new_source_starts_over() {
    let dir = app(&[("host", &host(", trusted = true"))]);
    let mut workspace = Workspace::open(dir.path(), false);
    let (_, mount) = parts(&workspace);
    assert!(mount.runs);
    workspace.luau("host", &mount);
    settle(&mut workspace, |workspace| shows(workspace) == "n=0");
    let edited = LuauMount {
        source: COMPONENT.replace("n=", "count ").into(),
        hash: source_hash(&COMPONENT.replace("n=", "count ")),
        ..mount
    };
    assert_eq!(workspace.luau("host", &edited), Shown::Starting);
    settle(
        &mut workspace,
        |workspace| matches!(workspace.luau("host", &edited), Shown::Drawn { tree: Node::Text(text), .. } if text.text == "count 0"),
    );
}

#[test]
fn a_source_over_the_limit_is_refused_where_it_is_drawn() {
    let long = format!(
        r#"return mod {{ view = function() return ui.luau {{ source = string.rep("-", {}) }} end }}"#,
        crate::luau_mount::MAX_SOURCE + 1
    );
    let error = view_of(&long).unwrap_err();
    assert!(error.contains("longer than"), "{error}");
}

#[test]
fn a_block_gets_no_modules() {
    let block = "return mod { view = function() return ui.text(tostring(require)) end }";
    let host = host(", trusted = true").replace(COMPONENT, block);
    let dir = app(&[("host", &host)]);
    write(dir.path(), "lib/word.luau", "return {}");
    let mut workspace = Workspace::open(dir.path(), false);
    settle(&mut workspace, |workspace| shows(workspace) == "nil");
}
