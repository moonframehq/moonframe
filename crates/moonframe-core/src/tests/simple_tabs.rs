//! The tabs of Simple's panel (`apps/simple/components/side-panel`): the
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

/// The chat `a`, whose agent is `doing`, up to its entry `newest`.
fn chat(ws: &mut Workspace, doing: &str, newest: &str) {
    let view = Data::map([("status", doing.into()), ("newest", newest.into())]);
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
    sized(&mut ws, 728, 480);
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

/// Drops the tab `carried` on `target`, `x` across it.
fn drop_tab(ws: &mut Workspace, carried: &str, target: &str, x: f64) {
    let msg = Data::map([
        ("tab_drop", target.into()),
        ("phase", "drop".into()),
        ("carry", Data::map([("panel_tab", carried.into())])),
        ("x", Data::Number(x)),
    ]);
    ws.send(PANEL, PANEL, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn tabs_stay_where_the_user_drags_them() {
    let source = window(BUDGET, "");
    let (dir, mut ws) = on_chat(&["right"], Some(&source));
    sized(&mut ws, 1500, 760);
    drop_tab(&mut ws, "chat-budget", "plugin-in-right", 0.2);
    assert_eq!(words(&ws), ["Budget", "In right"]);
    // The same one stays in front, and a new one comes last.
    assert_eq!(front(&ws).as_deref(), Some("chat-budget"));
    let two = window(&format!("{BUDGET}, {PACKING}"), "");
    save(&dir, &mut ws, Some(&two));
    assert_eq!(words(&ws), ["Budget", "In right", "Packing"]);
    drop_tab(&mut ws, "chat-budget", "chat-packing", 0.8);
    assert_eq!(words(&ws), ["In right", "Packing", "Budget"]);
    // One closed and opened again is back in its place.
    click(&mut ws, "close", "chat-packing");
    assert_eq!(words(&ws), ["In right", "Budget"]);
    click(&mut ws, "select", "chat-packing");
    assert_eq!(words(&ws), ["In right", "Packing", "Budget"]);
}

#[test]
fn plugins_keep_their_order_in_every_chat() {
    let (dir, mut ws) = simple(&["right"]);
    sized(&mut ws, 728, 480);
    let second = "return mod { region = 'right', tab = { title = 'Notes' }, view = function() return ui.text 'n' end }";
    write(&dir.path().join("plugin"), "mods/notes/main.luau", second);
    ws.reload();
    sized(&mut ws, 1500, 760);
    drop_tab(&mut ws, "plugin-notes", "plugin-in-right", 0.2);
    assert_eq!(words(&ws), ["Notes", "In right"]);
    // The one that showed still does, though it was only there as the first.
    assert_eq!(front(&ws).as_deref(), Some("in-right"));
    drop_tab(&mut ws, "plugin-in-right", "plugin-notes", 0.2);
    assert_eq!(front(&ws).as_deref(), Some("in-right"));
    drop_tab(&mut ws, "plugin-in-right", "plugin-notes", 0.8);
    assert_eq!(front(&ws).as_deref(), Some("in-right"));
    save(&dir, &mut ws, Some(&window(BUDGET, "")));
    let started = Data::map([
        ("started", Data::Integer(1)),
        ("chat", "a".into()),
        ("cwd", "/mods/window-7".into()),
        ("prompt", "a trip".into()),
    ]);
    ws.send(SHELL, SHELL, started);
    assert_eq!(words(&ws), ["Notes", "In right", "Budget"]);
    // An agent's tab still comes to the front by itself.
    assert_eq!(front(&ws).as_deref(), Some("chat-budget"));
}

#[test]
fn a_chat_can_have_tabs_and_no_window() {
    let source = window(BUDGET, "window = false");
    let (_dir, mut ws) = on_chat(&[], Some(&source));
    assert!(ws.slot("window-7#shown").is_none());
    // Only as much room as the activity bar and the panel take.
    let asked: Vec<_> = (ws.take_requests().into_iter())
        .map(|(_, request)| request)
        .collect();
    let room = |request: &Request| {
        matches!(
            request,
            Request::Grow(Room::AtLeast {
                width: 1048.0,
                height: 480.0
            })
        )
    };
    assert!(asked.iter().any(room), "{asked:?}");
    sized(&mut ws, 1048, 480);
    assert_eq!(shown(&ws), ["right"]);
}

#[test]
fn a_chat_without_tabs_shows_the_panel_only_when_asked() {
    let (_dir, mut ws) = on_chat(&[], None);
    sized(&mut ws, 1048, 480);
    assert_eq!(shown(&ws), Vec::<String>::new());
    ws.send(SHELL, SHELL, Data::map([("panel", true.into())]));
    assert_eq!(shown(&ws), ["right"]);
    assert_eq!(words(&ws)[0], "No tabs yet");
}

/// The panel of a chat without a window, after a click on its `+`.
fn plus(source: Option<&str>) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = on_chat(&[], source);
    sized(&mut ws, 1500, 760);
    ws.send(SHELL, SHELL, Data::map([("panel", true.into())]));
    ws.take_outbox();
    ws.send(PANEL, PANEL, Data::map([("add", true.into())]));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

/// What goes to the agent with a prompt the user sends.
fn context(ws: &mut Workspace) -> Option<String> {
    ws.take_outbox();
    let talk = "shell/agent-chat#talk-1";
    ws.send(talk, talk, Data::map([("suggest", "What it costs".into())]));
    let sent = ws.take_outbox();
    let (_, _, msg) = (sent.iter())
        .find(|(_, _, msg)| msg.get("prompt").is_some())
        .expect("a prompt is sent");
    match msg.get("context") {
        Some(Data::String(text)) => Some(text.to_string()),
        _ => None,
    }
}

#[test]
fn plus_opens_an_empty_tab_and_asks_nothing() {
    let (dir, mut ws) = plus(None);
    assert_eq!(words(&ws)[..2], ["New tab", "Empty tab"]);
    let sent = ws.take_outbox();
    assert!(
        sent.iter().all(|(_, _, msg)| msg.get("prompt").is_none()),
        "{sent:?}"
    );
    // Still there as the agent works on something else.
    chat(&mut ws, "working", "e2");
    assert_eq!(words(&ws)[..2], ["New tab", "Empty tab"]);
    // The agent's next tab takes its place.
    save(&dir, &mut ws, Some(&window(BUDGET, "window = false")));
    assert_eq!(words(&ws), ["Budget"]);
    assert_eq!(front(&ws).as_deref(), Some("chat-budget"));
}

#[test]
fn the_agent_is_told_of_an_empty_tab_while_there_is_one() {
    let (_dir, mut ws) = plus(None);
    assert!(context(&mut ws).is_some_and(|told| told.contains("props.tab")));
    click(&mut ws, "close", "blank");
    assert_eq!(words(&ws)[0], "No tabs yet");
    assert_eq!(context(&mut ws), None);
}

#[test]
fn an_empty_tab_opens_beside_the_agent_s() {
    let (dir, mut ws) = plus(Some(&window(BUDGET, "")));
    assert_eq!(words(&ws)[..3], ["Budget", "New tab", "Empty tab"]);
    // A second click opens no other.
    ws.send(PANEL, PANEL, Data::map([("add", true.into())]));
    assert_eq!(words(&ws)[..3], ["Budget", "New tab", "Empty tab"]);
    let two = window(&format!("{BUDGET}, {PACKING}"), "");
    save(&dir, &mut ws, Some(&two));
    assert_eq!(words(&ws), ["Budget", "Packing"]);
    assert_eq!(front(&ws).as_deref(), Some("chat-packing"));
}

#[test]
fn a_filled_tab_moved_to_a_window_leaves_no_empty_one() {
    let (dir, mut ws) = plus(None);
    save(&dir, &mut ws, Some(&window(BUDGET, "window = false")));
    assert_eq!(words(&ws), ["Budget"]);
    let places = "shell/window-places#places";
    let out = Data::map([("place", "tab-budget".into()), ("at", "window".into())]);
    ws.send(places, places, out);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(words(&ws)[0], "No tabs yet");
    assert_eq!(context(&mut ws), None);
}

#[test]
fn a_tab_the_panel_does_not_take_leaves_the_empty_one() {
    let mut tabs: Vec<_> = (0..8)
        .map(|n| format!("{{ id = 't{n}', title = 'T{n}' }}"))
        .collect();
    let (dir, mut ws) = plus(Some(&window(&tabs.join(", "), "")));
    let waits = |ws: &Workspace| words(ws).contains(&"Empty tab".to_owned());
    assert!(waits(&ws));
    // A ninth, and one whose id is no id.
    for more in [BUDGET, "{ id = '../x', title = 'X' }"] {
        tabs.push(more.into());
        save(&dir, &mut ws, Some(&window(&tabs.join(", "), "")));
        assert!(waits(&ws));
    }
}

/// What Simple draws each time its chat streams, with the panel open. Run by
/// hand:
/// `cargo test --release -p moonframe-core panel_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn panel_cost() {
    const ROUNDS: usize = 1000;
    let tabs: Vec<_> = (0..8)
        .map(|n| format!("{{ id = 't{n}', title = 'T{n}' }}"))
        .collect();
    let all = Some(tabs.join(", "));
    // Out: views in windows of their own, which the panel lists.
    let cases = [
        ("no tabs", None, &[][..]),
        ("8 tabs", all.clone(), &[][..]),
        (
            "8 tabs, 3 views in windows",
            all,
            &["main", "tab-t6", "tab-t7"][..],
        ),
    ];
    for (name, source, out) in cases {
        let source = source.map(|tabs| window(&tabs, ""));
        let (_dir, mut ws) = on_chat(&[], source.as_deref());
        sized(&mut ws, 1500, 760);
        ws.send(SHELL, SHELL, Data::map([("panel", true.into())]));
        for view in out {
            let place = Data::map([("place", (*view).into()), ("at", "window".into())]);
            ws.send(SHELL, SHELL, place);
        }
        let mut took = Vec::new();
        let mut on_cpu = None;
        for round in 0..ROUNDS + 50 {
            if round == 50 {
                on_cpu = cpu_time();
            }
            let started = std::time::Instant::now();
            chat(&mut ws, "working", &format!("e{round}"));
            if round >= 50 {
                took.push(started.elapsed());
            }
        }
        took.sort();
        let (p50, p95) = (took[ROUNDS / 2], took[ROUNDS * 95 / 100]);
        print!("{name}: p50 {p50:?}, p95 {p95:?}");
        // Over all the rounds: the clock it reads from moves in steps.
        if let Some((now, then)) = cpu_time().zip(on_cpu) {
            let rounds = u32::try_from(ROUNDS).unwrap_or(u32::MAX);
            print!("; on the CPU {:?} each", (now - then) / rounds);
        }
        println!();
    }
}

/// The time this thread has spent on a CPU (Linux), which a busy machine
/// does not add to as it does to the time that passes.
fn cpu_time() -> Option<std::time::Duration> {
    let stat = fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    let nanos = stat.split_whitespace().next()?.parse().ok()?;
    Some(std::time::Duration::from_nanos(nanos))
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
                    width: 1548.0,
                    height: 760.0
                })
            )]),
            "{asked:?}"
        );
    }
}

/// So it slides from the width the user left it at, and holds it as it goes.
#[test]
fn the_panel_keeps_the_width_the_user_dragged_it_to() {
    let (_dir, mut ws) = on_chat(&["right"], None);
    let sizes = Data::List(vec![Data::Integer(700), Data::Integer(420)]);
    let dragged = Data::map([("msg", "resized".into()), ("sizes", sizes)]);
    ws.send(SHELL, SHELL, dragged);
    let shell = format!("{:?}", ws.slot(SHELL).unwrap().view());
    assert!(shell.contains("size: Some(420.0)"), "{shell}");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn the_panel_lists_what_shows_in_other_windows() {
    let source = window(BUDGET, "");
    let (_dir, mut ws) = on_chat(&[], Some(&source));
    sized(&mut ws, 1900, 900);
    let place = Data::map([("place", "main".into()), ("at", "window".into())]);
    ws.send(SHELL, SHELL, place);
    let words_now = words(&ws);
    let at = words_now.iter().position(|word| word == "In other windows");
    assert_eq!(
        words_now.get(at.unwrap() + 1).map(String::as_str),
        Some("Trip")
    );
    // Its button puts it back beside the chat, and the list goes.
    let back = Data::map([("place", "main".into()), ("at", "beside".into())]);
    ws.send(PANEL, PANEL, back);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(!words(&ws).iter().any(|word| word == "In other windows"));
}
