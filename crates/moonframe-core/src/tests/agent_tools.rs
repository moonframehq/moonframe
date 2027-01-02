//! The tools plugins give agents (`agents.tools`), and which may.
use {
    super::*,
    crate::{AgentTool, Brief, Grants, Request, Roots},
};

const BRAIN: &str = r#"return mod {
    guarded = true,
    agents = {
        tools = {
            { name = "recall", about = "Looks it up.", reads = true, takes = {
                query = "A few plain words",
                most = { about = "How many", type = "number", optional = true },
            } },
            { name = "wipe", about = "Forgets all.", asks = true },
        },
    },
    init = function() return { asked = "" }, { { to = "app:brief", msg = { text = "Likes tea." } } } end,
    update = function(state, msg)
        if msg.tool == "recall" then
            state.asked = msg.args.query
            return state, { { to = "app:answer", msg = { call = msg.call, text = "Tea." } } }
        end
    end,
    view = function(state) return ui.text { state.asked } end,
}"#;

const ALL: Grants = Grants {
    read_chats: false,
    suggest: false,
    tools: true,
    brief: true,
    start_chats: false,
    keep_chats: false,
    poke_chats: false,
    jobs: false,
    pages: false,
    trail: false,
    host: crate::Granted::NONE,
};

/// An app with `BRAIN` as a plugin of the user's, and one in their folder.
fn app(dir: &Path) -> (Roots, PathBuf) {
    write(
        dir,
        "app/main.luau",
        "return mod { view = function() return ui.region 'side' end }",
    );
    write(dir, "brain/mods/brain/main.luau", BRAIN);
    write(dir, "user/mods/window-1/main.luau", BRAIN);
    let plugin = dir.join("brain");
    let roots = Roots::with_packages(
        dir.join("app"),
        vec![plugin.clone()],
        Some(dir.join("user")),
    );
    (roots, plugin)
}

fn call(ws: &Workspace, tool: &str, args: Data, asked: bool) -> Result<Data, String> {
    let tool = ws.agent_tool("brain", tool)?;
    ws.agent_call(("brain", tool), args, "c1", asked)
}

#[test]
fn only_built_in_tools_see_the_calling_agent_after_a_handoff() {
    let dir = tempfile::tempdir().unwrap();
    let (roots, plugin) = app(dir.path());
    let mut ws = Workspace::open(roots.trusting(&plugin), false);
    let current = Data::map([("current", true.into()), ("name", "Codex".into())]);
    let view = Data::map([("agents", Data::List(vec![current]))]);
    let chat = |id: &str, cwd: &str, view| {
        Data::map([
            ("id", id.into()),
            ("owner", SHELL.into()),
            ("cwd", cwd.into()),
            ("agent", "claude".into()),
            ("view", view),
        ])
    };
    let mut remote = chat("elsewhere", "/remote/window-2", Data::Nil);
    if let Data::Map(fields) = &mut remote {
        fields.insert("host".to_owned(), Data::map([("name", "Studio".into())]));
    }
    let chats = Data::List(vec![
        remote,
        chat("worktree", "/project", Data::Nil),
        chat("other", "/work/mods/window-2", Data::Nil),
        chat("first", "/mods/window-12", Data::Nil),
        chat("second", "/mods/window-2", view),
    ]);
    let claude = Data::map([("name", "Claude Code".into())]);
    let service = Data::map([
        ("cwd", "/mods".into()),
        ("chats", chats),
        ("controls", Data::map([("claude", claude)])),
    ]);
    let message = |ws: &Workspace, window: &str| {
        let mut msg = Data::map([("by", window.into())]);
        ws.link_agent_call("brain", &mut msg);
        msg
    };
    ws.set_host("chat", service.clone());
    let msg = message(&ws, "window-2");
    assert_eq!(msg.get("agent"), Some(&"Codex".into()));
    assert_eq!(
        msg.get("origin"),
        Some(&Data::map([
            ("chat", "second".into()),
            ("window", 2_i64.into())
        ]))
    );
    assert_eq!(
        message(&ws, "window-12").get("agent"),
        Some(&"Claude Code".into())
    );
    assert!(message(&ws, "window-1").get("agent").is_none());
    assert!(message(&ws, "window-1").get("origin").is_none());
    assert!(message(&ws, "").get("origin").is_none());
    assert_eq!(
        message(&ws, "chat:worktree").get("origin"),
        Some(&Data::map([
            ("chat", "worktree".into()),
            ("window", 0_i64.into())
        ]))
    );
    for (host, expected) in [("Studio", Some("elsewhere")), ("Other", None)] {
        let mut msg = Data::map([("by", "window-2".into()), ("host", host.into())]);
        ws.link_agent_call("brain", &mut msg);
        assert_eq!(
            msg.get("origin")
                .and_then(|o| o.get("chat"))
                .and_then(Data::as_str),
            expected
        );
    }

    let (roots, plugin) = app(dir.path());
    for pages in [false, true] {
        let grants = Grants { pages, ..ALL };
        let mut ws = Workspace::open(roots.clone().granting(&plugin, grants), false);
        ws.set_host("chat", service.clone());
        let msg = message(&ws, "window-2");
        assert_eq!(msg.get("by").and_then(Data::as_str), Some("window-2"));
        assert!(msg.get("agent").is_none());
        assert!(msg.get("origin").is_none());
    }
}

/// The user's yes is to the tool they were shown.
#[test]
fn a_tool_that_changed_since_it_was_shown_is_not_called() {
    let dir = tempfile::tempdir().unwrap();
    let (roots, plugin) = app(dir.path());
    let ws = Workspace::open(roots.granting(&plugin, ALL), false);
    let shown = ws.agent_tool("brain", "wipe").unwrap().clone();
    let run = |tool: &AgentTool| ws.agent_call(("brain", tool), Data::Nil, "c1", true);
    assert!(run(&shown).is_ok());
    for then in [
        AgentTool {
            about: "Forgets one thing.".to_owned(),
            ..shown.clone()
        },
        AgentTool {
            asks: false,
            ..shown.clone()
        },
    ] {
        assert!(run(&then).unwrap_err().contains("changed on the way"));
    }
    let gone = AgentTool {
        name: "gone".to_owned(),
        ..shown
    };
    assert!(run(&gone).unwrap_err().contains("no tool"));
}

#[test]
fn a_plugin_gives_tools_only_once_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let (roots, plugin) = app(dir.path());
    let mut ws = Workspace::open(roots.clone(), false);
    assert!(ws.agent_tools().is_empty());
    assert!(ws.brief("brain", None).unwrap_err().contains("chats.brief"));
    let refused = call(&ws, "wipe", Data::Nil, true).unwrap_err();
    assert!(refused.contains("chats.tools"), "{refused}");

    let mut ws = Workspace::open(roots.clone().granting(&plugin, ALL), false);
    let given = ws.agent_tools();
    // Not the user's folder: agents write windows there.
    let names: Vec<&str> = given.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["brain"]);
    let tools: Vec<&str> = given[0].tools.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(tools, ["recall", "wipe"]);
    assert!(ws.brief("brain", None).is_ok());
    assert!(ws.brief("window-1", None).is_err());
    assert!(ws.brief("gone", None).is_err());

    // One the app turns on is the app's.
    let ws = Workspace::open(roots.trusting(&plugin), false);
    assert_eq!(ws.agent_tools().len(), given.len());
}

#[test]
fn a_mod_works_its_pages_only_once_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let (roots, plugin) = app(dir.path());
    let ws = Workspace::open(roots.clone().granting(&plugin, ALL), false);
    let refused = ws.may_work_pages("brain").unwrap_err();
    assert!(refused.contains("pages.control"), "{refused}");
    let pages = Grants { pages: true, ..ALL };
    let ws = Workspace::open(roots.granting(&plugin, pages), false);
    assert_eq!(ws.may_work_pages("brain").as_deref(), Ok("brain"));
    // An agent can write one in the user's folder.
    assert!(ws.may_work_pages("window-1").is_err());
}

/// The app shows a plugin in a panel as a copy of it.
#[test]
fn a_copy_works_its_pages_as_those_that_draw_it_may() {
    let dir = tempfile::tempdir().unwrap();
    let (roots, plugin) = app(dir.path());
    let draws = |id: &str| {
        format!("return mod {{ view = function() return ui.mount {{ 'brain', id = '{id}' }} end }}")
    };
    write(dir.path(), "app/main.luau", &draws("panel"));
    write(dir.path(), "user/mods/window-1/main.luau", &draws("taken"));
    let pages = Grants { pages: true, ..ALL };
    let mut ws = Workspace::open(roots.clone().granting(&plugin, pages), false);
    for key in ["brain#panel", "brain#taken"] {
        assert!(ws.slot(key).is_some(), "{key}: {:?}", ws.problems());
    }
    assert_eq!(ws.may_work_pages("brain#panel").as_deref(), Ok("brain"));
    // One in the user's folder borrows no leave with a copy of its own.
    assert!(ws.may_work_pages("brain#taken").is_err());
    let access = ws.page_access("brain#panel").unwrap();
    ws.send(
        "brain#panel",
        "brain#panel",
        Data::map([("tool", "noop".into())]),
    );
    assert_eq!(ws.page_access("brain#panel").unwrap(), access);
    ws.reload();
    assert_ne!(ws.page_access("brain#panel").unwrap(), access);
    ws.set_roots(roots.granting(&plugin, ALL));
    assert!(ws.page_access("brain#panel").is_err());
}

#[test]
fn a_call_reaches_the_mod_and_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let (roots, plugin) = app(dir.path());
    let mut ws = Workspace::open(roots.granting(&plugin, ALL), false);
    let first = ws.take_requests();
    let brief = Request::Brief(Some(Brief {
        text: "Likes tea.".to_owned(),
        window: false,
    }));
    assert!(first.contains(&("brain".to_owned(), brief)), "{first:?}");

    let args = Data::map([("query", "drinks".into()), ("most", 3.into())]);
    let msg = call(&ws, "recall", args, false).unwrap();
    ws.send("brain", "brain", msg);
    let asked = ws.slot("brain").unwrap().state().unwrap().unwrap();
    assert_eq!(asked.get("asked"), Some(&"drinks".into()));
    let requests = ws.take_requests();
    let [(from, Request::Answer(answer))] = &requests[..] else {
        panic!("{requests:?}");
    };
    assert_eq!((from.as_str(), answer.call.as_str()), ("brain", "c1"));
    assert_eq!(answer.told, Ok("Tea.".to_owned()));
}

#[test]
fn a_call_is_what_the_tool_takes() {
    let dir = tempfile::tempdir().unwrap();
    let (roots, plugin) = app(dir.path());
    let ws = Workspace::open(roots.granting(&plugin, ALL), false);
    let query = ("query", Data::from("a"));
    for (args, problem) in [
        (Data::Nil, "needs `query`"),
        (Data::map([("query", 3.into())]), "`query` is a string"),
        (
            Data::map([query.clone(), ("most", "x".into())]),
            "`most` is a number",
        ),
        (Data::map([query, ("then", "x".into())]), "takes no `then`"),
        (Data::from("a"), "takes named values"),
    ] {
        let refused = call(&ws, "recall", args, false).unwrap_err();
        assert!(refused.contains(problem), "{refused}");
    }
    assert!(
        call(&ws, "wipe", Data::Nil, false)
            .unwrap_err()
            .contains("say yes")
    );
    assert!(call(&ws, "wipe", Data::Nil, true).is_ok());
    assert!(
        call(&ws, "gone", Data::Nil, true)
            .unwrap_err()
            .contains("no tool")
    );
}

#[test]
fn tools_that_would_fill_every_chat_are_an_error() {
    let tool = |name: usize, about: &str| format!("{{ name = 't{name}', about = '{about}' }}");
    let list = |count: usize, about: &str| {
        let tools: Vec<String> = (0..count).map(|name| tool(name, about)).collect();
        tools.join(", ")
    };
    assert_eq!(refused(&list(20, "Fine.")), "[]");
    assert!(refused(&list(21, "x")).contains("up to 20, not 21"));
    assert!(refused(&list(1, &"x".repeat(8001))).contains("every chat pays"));
    assert!(refused(&list(10, &"x".repeat(900))).contains("every chat pays"));
    let takes = |count: usize, about: &str| {
        let takes: Vec<String> = (0..count).map(|at| format!("v{at} = '{about}'")).collect();
        format!(
            "{{ name = 'a', about = 'x', takes = {{ {} }} }}",
            takes.join(", ")
        )
    };
    assert_eq!(refused(&takes(16, "Fine.")), "[]");
    assert!(refused(&takes(17, "x")).contains("up to 16, not 17"));
    assert!(refused(&takes(10, &"x".repeat(900))).contains("every chat pays"));
}

#[test]
fn each_window_s_mods_tell_chats_their_own_words() {
    let dir = tempfile::tempdir().unwrap();
    let (roots, plugin) = app(dir.path());
    write(dir.path(), "brain/mods/second/main.luau", BRAIN);
    let open = || Workspace::open(roots.clone().granting(&plugin, ALL), false);
    let mut ws = open();
    let say = |ws: &mut Workspace, name: &str, text: &str| {
        ws.brief(
            name,
            Some(Brief {
                text: text.to_owned(),
                window: false,
            }),
        )
    };
    let say_window = |ws: &mut Workspace, name: &str, text: &str| {
        ws.brief(
            name,
            Some(Brief {
                text: text.to_owned(),
                window: true,
            }),
        )
    };
    say(&mut ws, "brain", "Likes tea.").unwrap();
    // Another window starts from its own first words.
    let mut other = open();
    say(&mut other, "brain", "Nothing yet.").unwrap();
    let told = |ws: &Workspace| ws.briefs();
    assert_eq!(told(&ws), [("brain".to_owned(), "Likes tea.".to_owned())]);
    assert!(ws.window_briefs().is_empty());

    // Window-only briefs stay separate from general chat briefs, while sharing the budget.
    say_window(&mut ws, "second", "Use trip-map.").unwrap();
    assert_eq!(told(&ws), [("brain".to_owned(), "Likes tea.".to_owned())]);
    assert_eq!(ws.window_briefs(), [(
        "second".to_owned(),
        "Use trip-map.".to_owned()
    )]);

    // The mods of one plugin share its length; saying it again is no more.
    let long = "a".repeat(crate::MAX_BRIEF - 10);
    assert!(
        say(&mut ws, "brain", &long)
            .unwrap_err()
            .contains("together")
    );
    ws.brief("second", None).unwrap();
    say(&mut ws, "brain", &long).unwrap();
    say(&mut ws, "brain", &long).unwrap();
    let refused = say(&mut ws, "second", &long).unwrap_err();
    assert!(refused.contains("together"), "{refused}");
    say(&mut ws, "second", "Short.").unwrap();
    assert_eq!(told(&ws).len(), 2);
    assert!(ws.window_briefs().is_empty());
    ws.brief("brain", None).unwrap();
    assert_eq!(told(&ws), [("second".to_owned(), "Short.".to_owned())]);
    // Taken back with the permission.
    ws.set_roots(roots.clone());
    assert!(told(&ws).is_empty());
    assert!(ws.window_briefs().is_empty());
}

/// Splitting them over many mods gives a plugin no more.
#[test]
fn the_mods_of_a_plugin_share_what_one_may_give() {
    let dir = tempfile::tempdir().unwrap();
    let (roots, plugin) = app(dir.path());
    for (name, about) in [("b1", 5000), ("b2", 5000), ("b3", 10)] {
        let about = "x".repeat(about);
        let text = format!(
            "return mod {{ agents = {{ tools = {{ {{ name = 'a', about = '{about}' }} }} }}, view = function() return ui.text 'a' end }}"
        );
        write(dir.path(), &format!("brain/mods/{name}/main.luau"), &text);
    }
    let names = |ws: &Workspace| -> Vec<String> {
        let given = ws.agent_tools();
        given.into_iter().map(|one| one.name).collect()
    };
    let ws = Workspace::open(roots.clone().granting(&plugin, ALL), false);
    assert_eq!(names(&ws), ["b1"]);
    let refused = ws.agent_tool("b2", "a").unwrap_err();
    assert!(refused.contains("together"), "{refused}");
    // What the app turns on is its own.
    let ws = Workspace::open(roots.trusting(&plugin), false);
    assert_eq!(names(&ws), ["b1", "b2", "b3", "brain"]);
}

/// What is wrong with a mod that gives `tools`.
fn refused(tools: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let text = format!(
        "return mod {{ agents = {{ tools = {{ {tools} }} }}, view = function() return ui.text 'a' end }}"
    );
    write(dir.path(), "main.luau", &text);
    format!("{:?}", Workspace::open(dir.path(), false).problems())
}

#[test]
fn a_tool_that_agents_could_not_call_is_an_error() {
    for (tools, problem) in [
        ("{ name = 'Recall it', about = 'x' }", "a-z, 0-9 and _"),
        (
            "{ name = 'a', about = 'x' }, { name = 'a', about = 'y' }",
            "two are named",
        ),
        ("{ name = 'a' }", "about"),
        (
            "{ name = 'a', about = 'x', takes = { b = { about = 'y', type = 'list' } } }",
            "not a type",
        ),
    ] {
        let problems = refused(tools);
        assert!(problems.contains(problem), "{tools}: {problems}");
    }
}
