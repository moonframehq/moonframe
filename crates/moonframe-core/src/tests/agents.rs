//! What mods offer agents (`agents`), and what running it sends.
use {
    super::*,
    crate::{AgentView, SHELL, ViewAct},
};

const SHELL_MOD: &str = r#"return mod {
    guarded = true,
    agents = {
        commands = {
            { name = "add", about = "Adds one.", msg = "add" },
            { name = "say", about = "Says it.", msg = "say", value = "what to say" },
            { name = "clear", about = "Starts over.", msg = "clear", asks = true },
        },
        tells = function(state, app) return { count = state.count, there = app.system ~= nil } end,
    },
    init = function() return { count = 0, said = "" } end,
    update = function(state, msg)
        if msg == "add" then state.count += 1
        elseif msg == "clear" then state.count = 0
        elseif msg.msg == "say" then state.said = msg.value end
    end,
    view = function(state)
        return ui.column { ui.text { state.said }, ui.mount { "garden", id = "g" }, ui.mount { "secret", id = "s" } }
    end,
}"#;

fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", SHELL_MOD);
    for (name, agents) in [
        ("garden", "agents = true,"),
        ("secret", ""),
        ("hidden", "agents = true,"),
    ] {
        write(
            dir.path(),
            &format!("mods/{name}/main.luau"),
            &format!(
                r#"return mod {{ {agents} view = function() return ui.button {{ "In {name}", msg = "x" }} end }}"#
            ),
        );
    }
    dir
}

#[test]
fn agents_see_only_what_mods_offer_them() {
    let dir = folder();
    let ws = Workspace::open(dir.path(), false);
    let offers = ws.agent_offers();
    let shell = &offers[0];
    assert_eq!(
        (shell.name.as_str(), shell.view),
        (SHELL, AgentView::Closed)
    );
    assert_eq!(
        shell.tells,
        Ok(Data::map([("count", 0.into()), ("there", false.into())]))
    );
    assert!(offers.iter().all(|offer| !offer.name.contains("secret")));
    assert!(offers.iter().all(|offer| offer.name != "garden"));
    // Its mod's name is enough for the one copy that shows.
    let garden = ws.agent_view("garden").unwrap();
    assert!(garden.starts_with("garden#"), "{garden}");
    assert!(ws.agent_views().contains(&garden));
    for (name, problem) in [
        (SHELL, "does not offer its view"),
        ("secret", "does not offer its view"),
        ("hidden", "does not show now"),
        ("nothing", "no mod named"),
    ] {
        let refused = ws.agent_view(name).unwrap_err();
        assert!(refused.contains(problem), "{name}: {refused}");
    }
}

#[test]
fn a_command_sends_the_mod_its_message() {
    let dir = folder();
    let mut ws = Workspace::open(dir.path(), false);
    let mut run = |command: &str, value: Option<&str>, asked: bool| {
        let (to, msg) = ws.agent_command(SHELL, command, value, asked)?;
        // As the host sends it: guarded mods hear no other.
        ws.send(&to, &to, msg);
        Ok::<_, String>(ws.agent_offers().remove(0).tells.unwrap())
    };
    let told = run("add", None, false).unwrap();
    assert_eq!(told.get("count"), Some(&1.into()));
    assert!(run("say", None, false).unwrap_err().contains("what to say"));
    run("say", Some("hi"), false).unwrap();
    assert!(run("clear", None, false).unwrap_err().contains("say yes"));
    let told = run("clear", None, true).unwrap();
    assert_eq!(told.get("count"), Some(&0.into()));
    assert!(run("quit", None, true).unwrap_err().contains("no command"));
}

#[test]
fn a_guarded_mod_keeps_its_view() {
    let dir = tempfile::tempdir().unwrap();
    for (agents, problem) in [
        ("guarded = true, agents = true", "commands, not its view"),
        (r#"agents = { view = "asks" }"#, "expected true, false"),
        (
            r#"agents = { commands = { { name = "a", about = "", msg = "a" }, { name = "a", about = "", msg = "b" } } }"#,
            "two are named",
        ),
        (
            r#"agents = { commands = { { name = "Add one", about = "", msg = "a" } } }"#,
            "a-z",
        ),
    ] {
        write(
            dir.path(),
            "main.luau",
            &format!("return mod {{ {agents}, view = function() return ui.text 'x' end }}"),
        );
        let ws = Workspace::open(dir.path(), false);
        let error = ws.shell().error().expect(agents).to_string();
        assert!(error.contains(problem), "{error}");
    }
}

#[test]
fn the_user_is_asked_in_the_mods_words() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"return mod {
    agents = {
        commands = {
            { name = "drop", about = "Drops it.", msg = "drop", value = "its id", asks = true },
            { name = "add", about = "Adds one.", msg = "add" },
        },
        question = function(state, app, command, value)
            return if value == "7" then `{command} the seventh?` else nil, "Drop It"
        end,
    },
    view = function() return ui.text "x" end,
}"#,
    );
    let ws = Workspace::open(dir.path(), false);
    let ask = |command, value| ws.agent_question(SHELL, command, Some(value));
    let asked = ask("drop", "7").unwrap();
    assert_eq!(asked.asks, "drop the seventh?");
    assert_eq!(asked.about, "Drops it.");
    assert_eq!(asked.yes.as_deref(), Some("Drop It"));
    // Of the app's own words, the button only allows it.
    let plain = ask("drop", "8").unwrap();
    assert!(plain.asks.contains("drop with") && plain.yes.is_none());
    assert_eq!(ask("add", "7"), None);
}

#[test]
fn the_button_that_agrees_never_reads_as_a_no() {
    let says = |owner, label| crate::workspace::agents::yes_says(owner, label);
    for label in [
        "Delete",
        "Stop Sharing",
        "Löschen",
        "Add 3 \u{201c}notes\u{201d}\u{2026}",
    ] {
        assert_eq!(says("shell", label).as_deref(), Some(label));
    }
    assert_eq!(says("notes#2/row", " Note It ").as_deref(), Some("Note It"));
    for label in [
        "",
        "...",
        "Cancel",
        "cancel it",
        "Cancel\u{2026}",
        "\"No\", thanks",
        "Don\u{2019}t Allow",
        "Not Now",
        "Do Not Delete",
        "Please Cancel",
        "Do Nothing",
        "Decline",
        "Never",
        "Keep",
        "Can\u{200b}cel",
        "\u{202e}lecnaC",
        "Cancel\u{a0}it",
        "a\nb",
        "Longer than any button is",
    ] {
        assert_eq!(says("shell", label), None, "{label:?}");
    }
    // An agent wrote these, wherever they are mounted.
    for owner in [
        "window-3",
        "window-3#shown",
        "window-12#w12/card",
        "editor/window-7#shown",
        "editor/window-7#shown/card",
    ] {
        assert_eq!(says(owner, "Delete"), None, "{owner}");
    }
}

#[test]
fn a_ticked_box_and_a_switch_say_so() {
    let dir = tempfile::tempdir().unwrap();
    for (name, on) in [("checkbox", "checked"), ("switch", "on")] {
        let part = format!(
            "{}/../../app/components/{name}.luau",
            env!("CARGO_MANIFEST_DIR")
        );
        let source = fs::read_to_string(part).unwrap();
        write(dir.path(), &format!("components/{name}.luau"), &source);
        write(
            dir.path(),
            "main.luau",
            &format!(
                r#"local part = use "{name}"
return mod {{ view = function() return ui.column {{
    part {{ label = "Yes", {on} = true, msg = "a" }}, part {{ label = "No", {on} = false, msg = "b" }},
}} end }}"#
            ),
        );
        let ws = Workspace::open(dir.path(), false);
        let tree = ws.view_tree(SHELL, &|_| true, &|_, _| None).unwrap();
        let lines = tree.lines();
        assert!(lines.contains(r#""Yes" selected"#), "{lines}");
        assert!(!lines.contains(r#""No" selected"#), "{lines}");
    }
}

#[test]
fn a_mod_that_never_drew_is_looked_at_for_what_is_wrong() {
    let dir = folder();
    write(dir.path(), "mods/secret/main.luau", "return mod {");
    write(dir.path(), "mods/hidden/main.luau", "return mod {");
    let ws = Workspace::open(dir.path(), false);
    for name in ["secret", "hidden"] {
        let looked = ws.looked_as(name).unwrap();
        assert!(looked.starts_with(name), "{looked}");
        assert!(ws.slot(&looked).unwrap().view().is_none());
        assert!(!ws.view_problems(&[looked].into()).is_empty());
    }
    // One that works shows where it does, and what is wrong elsewhere is not
    // taken for its own.
    assert!(ws.looked_as("garden").unwrap().starts_with("garden#"));
    assert!(ws.looked_as("hid").is_err());
}

#[test]
fn only_the_shell_lets_agents_manage_plugins() {
    let dir = tempfile::tempdir().unwrap();
    let says = |agents: &str| format!("return mod {{ {agents} view = function() end }}");
    let allows = "agents = { plugins = true },";
    write(dir.path(), "main.luau", &says(""));
    write(dir.path(), "mods/other/main.luau", &says(allows));
    assert!(!Workspace::open(dir.path(), false).agents_manage_plugins());
    write(dir.path(), "main.luau", &says(allows));
    assert!(Workspace::open(dir.path(), false).agents_manage_plugins());
}

/// A shell that shows a chat's question, a way to its apps, and a window.
const ASKING: &str = r#"return mod {
    guarded = true,
    agents = { view = "ask" },
    keys = { ["secondary-j"] = "allow" },
    view = function(state)
        return ui.column {
            ui.text "What the user wrote",
            ui.row { tooltip = "Writing", msg = "writing", asks = false, ui.icon { name = "pencil" } },
            ui.button { "Delete", msg = "delete", asks = "Delete it all?" },
            ui.button { "Allow", msg = "allow" },
            ui.input { id = "draft", placeholder = "Ask anything", value = "a draft", change = "typed", submit = "sent" },
            ui.mount { "garden", id = "g" },
        }
    end,
}"#;

#[test]
fn an_agent_uses_the_shell_only_as_the_user_says_yes() {
    let dir = folder();
    write(dir.path(), "main.luau", ASKING);
    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let offer = ws.agent_offers().remove(0);
    assert_eq!(offer.view, AgentView::Ask);
    assert_eq!(ws.agent_view(SHELL).as_deref(), Ok(SHELL));
    // It is not one of those whose messages count as an agent's.
    assert!(!ws.agent_views().contains(SHELL));

    let own = |owner: &str| owner == SHELL;
    let tree = ws
        .agent_tree(SHELL, &own, &|_, _| Some("typed since".to_owned()))
        .unwrap();
    let lines = tree.lines();
    for hidden in ["the user wrote", "a draft", "typed since", "garden"] {
        assert!(!lines.contains(hidden), "{hidden}: {lines}");
    }
    let at = |name: &str| {
        let found = tree.nodes.iter().find(|node| node.name == name);
        found.expect(name).reference.clone()
    };
    let asks =
        |name: &str, act: ViewAct| ws.view_target(SHELL, &own, &at(name), &act).unwrap().asks;
    assert_eq!(asks("Writing", ViewAct::Click), None);
    let asked = |name, act| asks(name, act).unwrap();
    assert_eq!(asked("Delete", ViewAct::Click), "Delete it all?");
    assert!(asked("Allow", ViewAct::Click).contains("click \u{201c}Allow\u{201d}"));
    assert!(asked("Ask anything", ViewAct::Fill("x".to_owned())).contains("type in"));
    assert!(asked("Ask anything", ViewAct::Press("enter".to_owned())).contains("press enter"));
    // A key from a control that is free does what the shell's keys do.
    assert!(
        asked("Writing", ViewAct::Press("secondary-j".to_owned())).contains("press secondary-j")
    );

    // Pointing sends nothing, so any element will do.
    let (node, root) = ws.view_spot(SHELL, &own, &at("Allow")).unwrap();
    assert!(matches!(node, Node::Button(_)));
    assert!(!std::ptr::eq(node, root));
    assert!(ws.view_spot(SHELL, &own, "e0.99").is_err());
}

/// A page of the user's secrets, in Settings.
const KEYS: &str = r#"return mod {
    guarded = true,
    region = "settings",
    agents = { view = "point" },
    view = function()
        return ui.column {
            ui.text "hunter2",
            ui.button { "Delete key", msg = "delete", asks = false },
            ui.row { msg = "open", ui.text "deploy@web1" },
            ui.mount { "garden", id = "g" },
        }
    end,
}"#;

#[test]
fn an_agent_points_at_a_page_it_may_not_use() {
    let dir = folder();
    write(
        dir.path(),
        "main.luau",
        "return mod { view = function() return ui.text \"\" end }",
    );
    write(dir.path(), "mods/keys/main.luau", KEYS);
    let mut ws = Workspace::open(dir.path(), false);
    assert!(ws.agent_view("keys").is_err(), "it does not show");
    ws.set_mod_window("keys", Some(crate::WindowState::default()));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(ws.agent_view("keys").as_deref(), Ok("keys"));
    let offers = ws.agent_offers();
    let offer = offers.iter().find(|offer| offer.name == "keys").unwrap();
    assert_eq!(offer.view, AgentView::Point);
    assert!(ws.guards_view("keys") && !ws.agent_views().contains("keys"));

    let own = |owner: &str| owner == "keys";
    let tree = ws.agent_tree("keys", &own, &|_, _| None).unwrap();
    for hidden in ["hunter2", "deploy@web1"] {
        assert!(!tree.lines().contains(hidden), "{}", tree.lines());
    }
    assert!(tree.lines().contains("(unnamed row)"), "{}", tree.lines());
    let found = tree.nodes.iter().find(|node| node.name == "Delete key");
    let delete = &found.unwrap().reference;
    assert!(ws.view_spot("keys", &own, delete).is_ok());
    for act in [ViewAct::Click, ViewAct::Press("enter".to_owned())] {
        let refused = ws.agent_target("keys", &own, delete, &act).unwrap_err();
        assert!(refused.contains("only the user"), "{refused}");
    }

    // Which window shows a mod: its own, or the one it is drawn in.
    assert_eq!(ws.window_showing("keys").as_deref(), Some("keys"));
    let garden = ws
        .shown()
        .into_iter()
        .find(|name| name.starts_with("garden#"));
    assert_eq!(ws.window_showing(&garden.unwrap()).as_deref(), Some("keys"));
    assert_eq!(ws.window_showing(SHELL), None);
}

// It links the components, which Windows lets only some users do.
#[cfg(unix)]
#[test]
fn ready_made_controls_have_names_on_a_page_that_hides_its_text() {
    let dir = folder();
    write(
        dir.path(),
        "main.luau",
        "return mod { view = function() return ui.text \"\" end }",
    );
    let page = r#"local cards, checkbox, menu = use "choice-cards", use "checkbox", use "menu"
return mod {
    guarded = true,
    region = "settings",
    agents = { view = "point" },
    view = function()
        return ui.column {
            cards { event = "pick", options = { { id = "all", title = "Everywhere", description = "Every agent" }, { id = "one", title = "One folder" } } },
            checkbox { label = "Ask first", description = "Each time", msg = "ask" },
            menu { items = { { id = "copy", label = "Copy", detail = "As text" } }, event = "menu" },
        }
    end,
}"#;
    write(dir.path(), "mods/keys/main.luau", page);
    // Over the app itself, for its components.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let app = crate::AppLayer {
        path: dir.path().into(),
        keep: vec![],
    };
    let mut ws = Workspace::open(crate::Roots::bundled(root, vec![], app), false);
    ws.set_mod_window("keys", Some(crate::WindowState::default()));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let tree = ws.agent_tree("keys", &|_| true, &|_, _| None).unwrap();
    for name in [
        "Everywhere Every agent",
        "One folder",
        "Ask first Each time",
        "Copy As text",
    ] {
        assert!(tree.lines().contains(name), "{name}: {}", tree.lines());
    }
    assert!(!tree.lines().contains("(unnamed"), "{}", tree.lines());
}

#[test]
fn asks_takes_a_question_or_false() {
    let problems = |asks: &str| {
        let dir = folder();
        let main = format!(
            "return mod {{ view = function() return ui.button {{ \"Go\", msg = \"go\", asks = {asks} }} end }}"
        );
        write(dir.path(), "main.luau", &main);
        format!("{:?}", Workspace::open(dir.path(), false).problems())
    };
    assert_eq!(problems("false"), "[]");
    assert_eq!(problems("\"Sure?\""), "[]");
    assert!(problems("true").contains("the question, or false"));
}
