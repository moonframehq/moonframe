//! The tabs of Simple's panel (`examples/simple/components/side-panel`): the
//! plugins', and those the chat's agent lists in its window.
use {
    super::{
        simple_plugins::{shown, simple, sized},
        *,
    },
    crate::{Request, Room, SHELL},
};

const PANEL: &str = "shell/side-panel#side";

/// A window whose agent lists `tabs`.
fn window(tabs: &str, more: &str) -> String {
    format!(
        "return mod {{ tab = {{ title = 'Trip', props = {{ tabs = {{ {tabs} }}, {more} }} }},
            view = function(state, app, props)
                return ui.text(if props and props.tab then 'tab ' .. props.tab else 'window')
            end }}"
    )
}

const BUDGET: &str = "{ id = 'budget', title = 'Budget' }";
const PACKING: &str = "{ id = 'packing', title = 'Packing' }";

/// What `+` asks for.
const ASK: &str = "Show me this in a tab.";

/// The chat `a`, whose agent is `doing`, up to its entry `newest`.
fn chat(ws: &mut Workspace, doing: &str, newest: &str) {
    chat_on(ws, doing, newest, ASK, &[]);
}

/// The same, on the prompt `last` and with others `waiting`.
fn chat_on(ws: &mut Workspace, doing: &str, newest: &str, last: &str, waiting: &[&str]) {
    let text = |text: &str| Data::map([("type", "user".into()), ("text", text.into())]);
    let view = Data::map([
        ("status", doing.into()),
        ("newest", newest.into()),
        (
            "rows",
            Data::List(vec![text(last), Data::map([("type", "answer".into())])]),
        ),
        (
            "queue",
            Data::List(waiting.iter().map(|waits| text(waits)).collect()),
        ),
    ]);
    let chat = Data::map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-7".into()),
        ("status", "live".into()),
        ("view", view),
    ]);
    let service = Data::map([
        ("available", true.into()),
        ("chats", Data::List(vec![chat])),
    ]);
    ws.set_host("chat", service);
}

/// Simple on the chat `a`, with plugins for `regions` and its window as
/// `source`.
fn on_chat(regions: &[&str], source: Option<&str>) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(regions);
    save(&dir, &mut ws, source);
    chat(&mut ws, "idle", "e1");
    let started = Data::map([
        ("started", Data::Integer(1)),
        ("chat", "a".into()),
        ("cwd", "/mods/window-7".into()),
        ("prompt", "a trip".into()),
    ]);
    ws.send(SHELL, SHELL, started);
    ws.take_outbox();
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn save(dir: &tempfile::TempDir, ws: &mut Workspace, source: Option<&str>) {
    if let Some(source) = source {
        write(&dir.path().join("user"), "mods/window-7/main.luau", source);
        ws.reload();
    }
}

fn click(ws: &mut Workspace, key: &str, id: &str) {
    ws.send(PANEL, PANEL, Data::map([(key, id.into())]));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// The words of the panel: its tabs, its open menu, and what it says itself.
fn words(ws: &Workspace) -> Vec<String> {
    fn walk(node: &Node, out: &mut Vec<String>) {
        match node {
            Node::Text(text) => out.push(text.text.to_string()),
            Node::Stack(stack) => stack.children.iter().for_each(|child| walk(child, out)),
            Node::Popover(popover) if popover.open => {
                walk(&popover.content, out);
            },
            _ => {},
        }
    }
    let mut out = Vec::new();
    walk(ws.slot(PANEL).unwrap().view().unwrap(), &mut out);
    out
}

/// What the panel's front tab draws: a plugin's mod, or an agent's tab.
fn front(ws: &Workspace) -> Option<String> {
    let mut found = None;
    ws.slot(PANEL).unwrap().view().unwrap().mounts(&mut |node| {
        found = match node {
            Node::Mount(name) => Some(name.to_string()),
            Node::Instance(instance) => Some(instance.id.to_string()),
            _ => None,
        };
    });
    found
}

#[test]
fn each_plugin_is_a_tab() {
    let (dir, mut ws) = simple(&["right"]);
    let second = "return mod { region = 'right', tab = { title = 'My Notes' }, view = function() return ui.text 'n' end }";
    write(&dir.path().join("plugin"), "mods/notes/main.luau", second);
    ws.reload();
    assert_eq!(words(&ws), ["In right", "My Notes"]);
    assert_eq!(front(&ws).as_deref(), Some("in-right"));
    click(&mut ws, "select", "plugin-notes");
    assert_eq!(front(&ws).as_deref(), Some("notes"));
}

#[test]
fn an_agent_s_newest_tab_shows_until_the_user_picks() {
    let source = window(BUDGET, "");
    let (dir, mut ws) = on_chat(&["right"], Some(&source));
    sized(&mut ws, 1500, 760);
    assert_eq!(words(&ws), ["In right", "Budget"]);
    assert_eq!(front(&ws).as_deref(), Some("chat-budget"));
    // Drawn as an instance told which tab it is.
    let drawn = ws.slot("window-7#chat-budget").unwrap().view().unwrap();
    assert!(matches!(drawn, Node::Text(text) if &*text.text == "tab budget"));
    let two = window(&format!("{BUDGET}, {PACKING}"), "");
    save(&dir, &mut ws, Some(&two));
    assert_eq!(front(&ws).as_deref(), Some("chat-packing"));
    // Picked, it stays in front as the agent adds more.
    click(&mut ws, "select", "plugin-in-right");
    let three = window(
        &format!("{BUDGET}, {PACKING}, {{ id = 'more', title = 'More' }}"),
        "",
    );
    save(&dir, &mut ws, Some(&three));
    assert_eq!(front(&ws).as_deref(), Some("in-right"));
}

#[test]
fn a_closed_tab_comes_back_from_the_menu() {
    let source = window(&format!("{BUDGET}, {PACKING}"), "");
    let (_dir, mut ws) = on_chat(&[], Some(&source));
    sized(&mut ws, 1500, 760);
    click(&mut ws, "close", "chat-packing");
    assert_eq!(words(&ws), ["Budget"]);
    ws.send(PANEL, PANEL, "menu".into());
    assert_eq!(words(&ws), ["Budget", "Closed", "Packing"]);
    click(&mut ws, "select", "chat-packing");
    assert_eq!(words(&ws), ["Budget", "Packing"]);
    assert_eq!(front(&ws).as_deref(), Some("chat-packing"));
}

#[test]
fn a_chat_can_have_tabs_and_no_window() {
    let source = window(BUDGET, "window = false");
    let (_dir, mut ws) = on_chat(&[], Some(&source));
    assert!(ws.slot("window-7#shown").is_none());
    // Only as much room as the panel takes.
    let asked: Vec<_> = (ws.take_requests().into_iter())
        .map(|(_, request)| request)
        .collect();
    let room = |request: &Request| {
        matches!(
            request,
            Request::Grow(Room::AtLeast {
                width: 1000.0,
                height: 480.0
            })
        )
    };
    assert!(asked.iter().any(room), "{asked:?}");
    sized(&mut ws, 1000, 480);
    assert_eq!(shown(&ws), ["right"]);
}

#[test]
fn a_chat_without_tabs_shows_the_panel_only_when_asked() {
    let (_dir, mut ws) = on_chat(&[], None);
    sized(&mut ws, 1000, 480);
    assert_eq!(shown(&ws), Vec::<String>::new());
    ws.send(SHELL, SHELL, Data::map([("panel", true.into())]));
    assert_eq!(shown(&ws), ["right"]);
    assert_eq!(words(&ws)[0], "No tabs yet");
}

#[test]
fn plus_asks_the_agent_and_waits_for_its_tab() {
    let (dir, mut ws) = on_chat(&[], None);
    sized(&mut ws, 1000, 480);
    ws.send(SHELL, SHELL, Data::map([("panel", true.into())]));
    ws.take_outbox();
    let ask = Data::map([("newest", "e1".into()), ("count", Data::Integer(0))]);
    ws.send(PANEL, PANEL, Data::map([("ask", ask)]));
    let sent = ws.take_outbox();
    let (to, from, msg) = (sent.iter())
        .find(|(_, _, msg)| msg.get("prompt").is_some())
        .unwrap();
    // The shell's, so the provider takes it (`starters`).
    assert_eq!((to.as_str(), from.as_str()), ("chat", PANEL));
    assert_eq!(msg.get("chat"), Some(&"a".into()));
    assert!(matches!(msg.get("context"), Some(Data::String(how)) if how.contains("props.tab")));
    assert_eq!(words(&ws)[..2], ["New tab", "Building a tab"]);
    // Still, while the agent works.
    chat(&mut ws, "working", "e2");
    assert_eq!(words(&ws)[0], "New tab");
    save(&dir, &mut ws, Some(&window(BUDGET, "window = false")));
    assert_eq!(words(&ws), ["Budget"]);
    assert_eq!(front(&ws).as_deref(), Some("chat-budget"));
}

#[test]
fn an_agent_that_opens_no_tab_leaves_none() {
    let (_dir, mut ws) = on_chat(&[], None);
    sized(&mut ws, 1000, 480);
    ws.send(SHELL, SHELL, Data::map([("panel", true.into())]));
    let ask = Data::map([("newest", "e1".into()), ("count", Data::Integer(0))]);
    ws.send(PANEL, PANEL, Data::map([("ask", ask)]));
    chat(&mut ws, "working", "e2");
    chat(&mut ws, "idle", "e3");
    assert_eq!(words(&ws)[0], "No tabs yet");
    // Nor does it wait for one again as the agent does something else.
    chat_on(&mut ws, "working", "e4", "And the weather?", &[]);
    assert_eq!(words(&ws)[0], "No tabs yet");
}

#[test]
fn a_tab_asked_for_while_the_agent_works_waits_its_turn() {
    let (_dir, mut ws) = on_chat(&[], None);
    sized(&mut ws, 1000, 480);
    ws.send(SHELL, SHELL, Data::map([("panel", true.into())]));
    let ask = Data::map([("newest", "e1".into()), ("count", Data::Integer(0))]);
    ws.send(PANEL, PANEL, Data::map([("ask", ask)]));
    chat_on(&mut ws, "working", "e2", "And the weather?", &[ASK]);
    assert_eq!(words(&ws)[0], "New tab");
}

#[test]
fn a_reply_is_about_the_chat_that_asked() {
    let (_dir, mut ws) = on_chat(&[], None);
    sized(&mut ws, 1000, 480);
    ws.send(SHELL, SHELL, Data::map([("panel", true.into())]));
    ws.take_outbox();
    let ask = Data::map([("newest", "e1".into()), ("count", Data::Integer(0))]);
    ws.send(PANEL, PANEL, Data::map([("ask", ask)]));
    let sent = ws.take_outbox();
    let id = (sent.iter())
        .find_map(|(_, _, msg)| msg.get("prompt").and(msg.get("id")))
        .unwrap();
    // Another chat shows by the time the agent turns out to be gone.
    let other = Data::map([("chat", "b".into()), ("window", Data::Integer(8))]);
    ws.send(SHELL, SHELL, Data::map([("open", other)]));
    let failed = Data::map([
        ("reply", id.clone()),
        ("ok", false.into()),
        ("error", "It ended.".into()),
    ]);
    ws.send(PANEL, PANEL, failed);
    assert!(!words(&ws).contains(&"It ended.".to_owned()));
    let first = Data::map([("chat", "a".into()), ("window", Data::Integer(7))]);
    ws.send(SHELL, SHELL, Data::map([("open", first)]));
    assert_eq!(words(&ws)[..2], ["It ended.", "No tabs yet"]);
}

#[test]
fn tabs_that_are_not_well_formed_are_left_out() {
    let source = window(
        &format!("'text', {{ title = 'No id' }}, {{ id = '../x' }}, {BUDGET}, {BUDGET}"),
        "",
    );
    let (_dir, mut ws) = on_chat(&[], Some(&source));
    sized(&mut ws, 1500, 760);
    assert_eq!(words(&ws), ["Budget"]);
}

#[test]
fn an_agent_asks_for_room_for_the_panel_too() {
    let (_dir, mut ws) = on_chat(&["right"], None);
    ws.take_requests();
    // Each time it asks, as the user may have made it small again.
    for _ in 0..2 {
        ws.send(SHELL, SHELL, "make-room".into());
        let asked = ws.take_requests();
        assert!(
            matches!(asked[..], [(
                _,
                Request::Grow(Room::AtLeast {
                    width: 1500.0,
                    height: 760.0
                })
            )]),
            "{asked:?}"
        );
    }
}
