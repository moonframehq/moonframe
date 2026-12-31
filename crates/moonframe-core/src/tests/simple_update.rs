//! Simple's update button (`apps/simple/components/update-button`) in its
//! two bars: the room its card asks for, and when it shows.
use {
    super::{
        simple_plugins::{simple, simple_kept, sized},
        *,
    },
    crate::{Request, Room, SHELL, Update},
};

const BUTTON: &str = "shell/update-button#update";

fn offer(ws: &mut Workspace) {
    publish(ws, "offered");
}

fn publish(ws: &mut Workspace, step: &str) {
    let update = Data::map([
        ("step", step.into()),
        ("version", "2.0.0".into()),
        ("page", "https://example.com".into()),
        ("installs", true.into()),
        ("notes", Data::List(vec!["Faster".into(), "Safer".into()])),
    ]);
    ws.set_host("update", update);
}

fn is_open(ws: &Workspace) -> bool {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let state = ws.slot(BUTTON).unwrap().state().unwrap().unwrap();
    state.get("open") == Some(&Data::Bool(true))
}

#[test]
fn a_launcher_makes_room_for_the_card_and_takes_it_back() {
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 680, 184);
    offer(&mut ws);
    ws.take_requests();
    ws.send(SHELL, BUTTON, "toggle".into());
    assert!(is_open(&ws));
    let asked = ws.take_requests();
    assert!(
        matches!(asked[..], [(_, Request::Grow(Room::AtLeast { height, .. }))] if height >= 400.0),
        "{asked:?}"
    );

    // An install failed: nothing is offered, and nothing stays open.
    ws.send("app:update", BUTTON, "ended".into());
    assert!(!is_open(&ws));
    let asked = ws.take_requests();
    assert!(
        matches!(asked[..], [(_, Request::Grow(Room::Back))]),
        "{asked:?}"
    );
}

#[test]
fn a_card_opened_while_downloading_has_room_for_the_notes_a_cancel_brings_back() {
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 680, 184);
    publish(&mut ws, "downloading");
    ws.take_requests();
    ws.send(SHELL, BUTTON, "toggle".into());
    assert!(is_open(&ws));
    let asked = ws.take_requests();
    assert!(
        matches!(asked[..], [(_, Request::Grow(Room::AtLeast { height, .. }))] if height >= 400.0),
        "{asked:?}"
    );
}

#[test]
fn an_app_s_bar_has_the_same_button() {
    let (dir, mut ws) = simple(&[]);
    let source = "return mod { tab = { title = 'Habits', props = { app = true } },
        view = function() return ui.text 'habits' end }";
    write(&dir.path().join("user"), "mods/window-7/main.luau", source);
    ws.reload();
    let chat = Data::map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-7".into()),
        ("status", "live".into()),
    ]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("chats", Data::List(vec![chat])),
        ]),
    );
    sized(&mut ws, 1100, 700);
    offer(&mut ws);
    ws.send(SHELL, BUTTON, "toggle".into());
    ws.take_requests();

    ws.send(SHELL, SHELL, Data::map([("activity", "window-7".into())]));
    sized(&mut ws, 1100, 700);
    let shell = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    assert_eq!(shell.get("app"), Some(&Data::from("window-7")));
    // Never away, so it didn't ask to draw again, and its card stays.
    assert!(is_open(&ws));
    let asked = ws.take_requests();
    assert!(
        !asked
            .iter()
            .any(|(_, request)| matches!(request, Request::Update(Update::Draw))),
        "{asked:?}"
    );
}

fn updated(ws: &mut Workspace) {
    let update = Data::map([
        ("step", "updated".into()),
        ("version", "2.0.0".into()),
        ("since", "1.9.0".into()),
        ("page", "https://example.com/releases".into()),
        ("installs", false.into()),
        ("notes", Data::List(vec![])),
        ("repo", "o/r".into()),
        ("tags", Data::List(vec!["apps-v".into(), "simple-v".into()])),
    ]);
    ws.set_host("update", update);
}

fn chat_service(ws: &mut Workspace, agent: &str, modes: &[&str]) {
    let choices = modes.iter().map(|id| Data::map([("id", (*id).into())]));
    let mode = Data::map([("choices", Data::List(choices.collect()))]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("default", agent.into()),
            ("agents", Data::List(vec![agent.into()])),
            (
                "controls",
                Data::map([(agent, Data::map([("mode", mode)]))]),
            ),
            ("chats", Data::List(vec![])),
        ]),
    );
}

fn saw(ws: &mut Workspace) -> bool {
    ws.take_requests()
        .iter()
        .any(|(_, request)| matches!(request, Request::Update(Update::Seen)))
}

/// As the chat of `n` tells the shell once its session is there.
fn started(n: i64) -> Data {
    Data::map([
        ("started", Data::Integer(n)),
        ("chat", format!("chat-{n}").as_str().into()),
        ("cwd", format!("/mods/window-{n}").as_str().into()),
        ("prompt", "Asked".into()),
    ])
}

fn started_chats(ws: &mut Workspace) -> Vec<Data> {
    let outbox = ws.take_outbox().into_iter().map(|(_, _, msg)| msg);
    outbox.filter(|msg| msg.get("start").is_some()).collect()
}

fn draft(ws: &Workspace, seat: i64) -> Option<Data> {
    let slot = ws.slot(&format!("shell/agent-chat#talk-{seat}"))?;
    slot.state().unwrap().unwrap().get("draft").cloned()
}

/// The seat of the chat that shows, new or not.
fn shown(ws: &Workspace) -> i64 {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    match (state.get("current"), state.get("last")) {
        (Some(Data::Integer(n)), _) => *n,
        (_, Some(Data::Integer(last))) => last + 1,
        other => panic!("{other:?}"),
    }
}

/// What the user was writing for a new chat is there again after the news.
#[test]
fn what_s_new_leaves_a_draft_for_the_next_new_chat() {
    let (_dir, mut ws) = simple_kept(&[], &[], Some(Box::new(Memory::default())));
    sized(&mut ws, 1100, 700);
    chat_service(&mut ws, "claude", &["default"]);
    updated(&mut ws);
    let words = || Some("A map of my runs".into());
    let typed = [
        ("msg", "draft".into()),
        ("value", "A map of my runs".into()),
    ];
    ws.send(
        "shell/agent-chat#talk-1",
        "shell/agent-chat#talk-1",
        Data::map(typed),
    );
    ws.take_outbox();

    ws.send(SHELL, BUTTON, "ask".into());
    assert_eq!(shown(&ws), 2);
    assert_eq!(started_chats(&mut ws).len(), 1);

    // Left before it started, it is asked in another chat, never twice in one.
    ws.send(SHELL, SHELL, "new".into());
    assert_eq!((shown(&ws), draft(&ws, 1)), (1, words()));
    ws.send(SHELL, BUTTON, "ask".into());
    assert_eq!(shown(&ws), 3);
    ws.send(SHELL, SHELL, started(3));
    assert!(saw(&mut ws));
    assert_eq!(shown(&ws), 3);

    ws.send(SHELL, SHELL, "new".into());
    assert_eq!((shown(&ws), draft(&ws, 1)), (1, words()));
    // Sent, no later chat takes a number one had already.
    ws.send(SHELL, SHELL, started(1));
    assert!(!saw(&mut ws));
    ws.send(SHELL, SHELL, "new".into());
    assert_eq!(shown(&ws), 4);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// With no agent the question waits, over a launch too: sent then, its agent
/// still gets the note and a mode that asks.
#[test]
fn what_s_new_waits_for_an_agent_over_a_launch_with_its_note() {
    const TALK: &str = "shell/agent-chat#talk-2";
    let store = Memory::default();
    let waits = Data::map([
        ("available", true.into()),
        ("agents", Data::List(vec![])),
        ("chats", Data::List(vec![])),
        ("setup", Data::map([("looked", true.into())])),
    ]);
    let (_dir, mut ws) = simple_kept(&[], &[], Some(Box::new(store.clone())));
    sized(&mut ws, 1100, 700);
    ws.set_host("chat", waits);
    updated(&mut ws);
    ws.send(SHELL, BUTTON, "ask".into());
    assert_eq!(draft(&ws, 2), Some("What's new in Simple 2.0.0?".into()));
    assert!(!saw(&mut ws));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.flush();
    drop(ws);

    let (_dir, mut ws) = simple_kept(&[], &[], Some(Box::new(store)));
    sized(&mut ws, 1100, 700);
    chat_service(&mut ws, "codex", &["full-access", "read-only"]);
    ws.take_outbox();
    let send = [
        ("msg", "send".into()),
        ("value", "What's new in Simple 2.0.0?".into()),
    ];
    ws.send(TALK, TALK, Data::map(send));
    let start = started_chats(&mut ws).remove(0);
    assert_eq!(start.get("mode"), Some(&"read-only".into()));
    let context = format!("{:?}", start.get("context"));
    assert!(context.contains("`apps-v1.9.0`"), "{context}");
}

/// The user sees a short question; where the diff is goes to the agent alone.
#[test]
fn what_s_new_asks_a_new_chat_with_a_note_for_its_agent() {
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 1100, 700);
    chat_service(&mut ws, "claude", &["bypassPermissions", "default"]);
    updated(&mut ws);
    ws.take_requests();
    ws.take_outbox();
    // No card to open: there is nothing to install.
    ws.send(SHELL, BUTTON, "toggle".into());
    assert!(!is_open(&ws));

    ws.send(SHELL, BUTTON, "ask".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    // Not until its chat started.
    assert!(!saw(&mut ws));
    let outbox = ws.take_outbox();
    let start = outbox
        .iter()
        .map(|(_, _, msg)| msg)
        .find(|msg| msg.get("start").is_some())
        .expect("a chat starts");
    assert_eq!(start.get("mode"), Some(&"default".into()));
    let Some(Data::String(context)) = start.get("context") else {
        panic!("{start:?}");
    };
    for part in [
        "`apps-v2.0.0` or `simple-v2.0.0`",
        "`apps-v1.9.0` or `simple-v1.9.0`",
        "https://api.github.com/repos/o/r/compare/",
    ] {
        assert!(context.contains(part), "{part}");
    }
    let talk = ws.slot("shell/agent-chat#talk-2").unwrap();
    let talk = talk.state().unwrap().unwrap();
    let prompt = talk
        .get("waiting")
        .and_then(|waiting| waiting.get("prompt"));
    assert_eq!(prompt, Some(&"What's new in Simple 2.0.0?".into()));

    // A second click while it starts asks nothing more.
    ws.send(SHELL, BUTTON, "ask".into());
    assert!(started_chats(&mut ws).is_empty());

    ws.send(SHELL, SHELL, started(2));
    assert!(saw(&mut ws));

    // The next new chat is not told of it.
    ws.send(SHELL, SHELL, "new".into());
    let shell = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    assert_eq!(shell.get("aside"), None);
}

#[test]
fn what_s_new_can_be_put_away_without_a_chat() {
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 1100, 700);
    chat_service(&mut ws, "claude", &["bypassPermissions", "default"]);
    updated(&mut ws);
    ws.take_requests();
    ws.take_outbox();
    ws.send(SHELL, BUTTON, "seen".into());
    assert!(saw(&mut ws));
    assert!(
        !ws.take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("start").is_some())
    );
}

/// With no agent here the question waits, for the user to pick a computer that
/// has one: that agent has to know where to look too.
#[test]
fn what_s_new_tells_an_agent_on_another_computer_too() {
    const TALK: &str = "shell/agent-chat#talk-2";
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 1100, 700);
    let modes = ["full-access", "read-only"].map(|id| Data::map([("id", id.into())]));
    let mode = Data::map([("choices", Data::List(modes.to_vec()))]);
    let here = Data::map([(
        "choices",
        Data::List(vec![Data::map([("id", "default".into())])]),
    )]);
    let host = Data::map([
        ("id", "studio".into()),
        ("name", "Studio".into()),
        ("state", "ready".into()),
        ("agents", Data::List(vec!["codex".into()])),
        (
            "controls",
            Data::map([("codex", Data::map([("mode", mode)]))]),
        ),
    ]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("agents", Data::List(vec![])),
            // Codex here names its modes otherwise: that one gets its own.
            (
                "controls",
                Data::map([("codex", Data::map([("mode", here)]))]),
            ),
            ("chats", Data::List(vec![])),
            ("hosts", Data::List(vec![host])),
        ]),
    );
    updated(&mut ws);
    ws.send(SHELL, BUTTON, "ask".into());
    ws.send(TALK, TALK, Data::map([("machine", "studio".into())]));
    ws.take_outbox();
    let send = [
        ("msg", "send".into()),
        ("value", "What's new in Simple 2.0.0?".into()),
    ];
    ws.send(TALK, TALK, Data::map(send));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let outbox = ws.take_outbox();
    let mut starts = outbox.iter().map(|(_, _, msg)| msg);
    let start = starts.find(|msg| msg.get("start").is_some());
    let start = start.expect("a chat starts");
    assert_eq!(start.get("host"), Some(&"studio".into()));
    let modes = start.get("modes").and_then(|modes| modes.get("codex"));
    assert_eq!(modes, Some(&"read-only".into()));
    let Some(Data::String(context)) = start.get("context") else {
        panic!("{start:?}");
    };
    for part in ["another computer than the app", "`apps-v1.9.0`", "compare/"] {
        assert!(context.contains(part), "{part}");
    }
}

/// It reads what anyone whose change was merged wrote, so an agent with no
/// mode that asks gets one that can't act, not the one last picked.
#[test]
fn what_s_new_never_starts_an_agent_that_acts_unasked() {
    const PLAN: &str = "https://agentclientprotocol.com/protocol/session-modes#plan";
    const PILOT: &str = "https://agentclientprotocol.com/protocol/session-modes#autopilot";
    for (agent, modes, expected) in [
        ("codex", ["full-access", "read-only"], "read-only"),
        ("copilot", [PILOT, PLAN], PLAN),
        ("opencode", ["build", "plan"], "plan"),
        ("gemini", ["plan", "default"], "default"),
    ] {
        let (_dir, mut ws) = simple(&[]);
        sized(&mut ws, 1100, 700);
        chat_service(&mut ws, agent, &modes);
        updated(&mut ws);
        ws.take_outbox();
        ws.send(SHELL, BUTTON, "ask".into());
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let start = started_chats(&mut ws).remove(0);
        assert_eq!(start.get("mode"), Some(&expected.into()), "{agent}");
    }
}

/// The agent last picked is asked, but never in the mode picked for it then,
/// here or on another computer.
#[test]
fn what_s_new_asks_the_agent_last_picked_in_a_careful_mode() {
    const FIRST: &str = "shell/agent-chat#talk-1";
    const TALK: &str = "shell/agent-chat#talk-2";
    let choices = ["full-access", "read-only"].map(|id| Data::map([("id", id.into())]));
    let mode = Data::map([
        ("choices", Data::List(choices.to_vec())),
        ("current", "full-access".into()),
    ]);
    let controls = Data::map([("codex", Data::map([("mode", mode)]))]);
    let agents = || Data::List(vec!["claude".into(), "codex".into()]);
    for host in [None, Some("studio")] {
        let (_dir, mut ws) = simple(&[]);
        sized(&mut ws, 1100, 700);
        let studio = Data::map([
            ("id", "studio".into()),
            ("name", "Studio".into()),
            ("state", "ready".into()),
            ("agents", agents()),
            ("controls", controls.clone()),
        ]);
        let mut service = vec![
            ("available", true.into()),
            ("default", "claude".into()),
            ("preferred_agent", "codex".into()),
            ("controls", controls.clone()),
            ("chats", Data::List(vec![])),
            ("hosts", Data::List(vec![studio])),
            ("agents", agents()),
        ];
        if host.is_some() {
            // The question waits here, for the computer to be picked.
            service.push(("agents", Data::List(vec![])));
            service.push(("setup", Data::map([("looked", true.into())])));
        }
        ws.set_host("chat", Data::map(service));
        ws.send(FIRST, FIRST, Data::map([("pick_agent", "codex".into())]));
        let free = Data::map([("pick:mode:mode", "full-access".into())]);
        ws.send(FIRST, FIRST, free);
        updated(&mut ws);
        ws.take_outbox();
        ws.send(SHELL, BUTTON, "ask".into());
        if let Some(host) = host {
            ws.send(TALK, TALK, Data::map([("machine", host.into())]));
            ws.take_outbox();
            let send = [("msg", "send".into()), ("value", "What's new?".into())];
            ws.send(TALK, TALK, Data::map(send));
        }
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let start = started_chats(&mut ws).remove(0);
        let careful = Some(Data::from("read-only"));
        let Some(host) = host else {
            assert_eq!(start.get("start"), Some(&"codex".into()));
            assert_eq!(start.get("mode"), careful.as_ref());
            continue;
        };
        assert_eq!(start.get("host"), Some(&host.into()));
        assert_eq!(start.get("prefers"), Some(&"codex".into()));
        assert_eq!(start.get("mode"), None);
        let modes = start.get("modes").and_then(|modes| modes.get("codex"));
        assert_eq!(modes, careful.as_ref());
    }
}
