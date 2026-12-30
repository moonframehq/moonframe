//! A window with real controls and a recording parent. No provider or network.
use {
    super::*,
    crate::{Acting, Input, ViewAct, ViewTree},
    std::time::Instant,
};

const WINDOW: &str = "window-1#shown";
const CHAT: &str = "window-1#shown/messaging-workspace#chat";
const LOCAL: &str = r#"
local chat = use "messaging-workspace"
return mod {
    view = function()
        return chat { id = "chat", title = "Studio", rooms = {
            { id = "design", name = "design", kind = "channel", topic = "Critique",
                messages = { { id = "m", author = "Mia", text = "Review [A]" } } },
            { id = "ana", name = "Ana", kind = "dm", unread = 2,
                messages = { { id = "m", text = "Local note", mine = true, state = "delivered" } } },
        } }
    end,
}
"#;

const CONNECTED: &str = r#"
local chat = use "messaging-workspace"
return mod {
    saved = false,
    init = function() return { events = {} } end,
    update = function(state, msg)
        if type(msg) == "table" then
            table.insert(state.events, msg)
        else state.mode = msg end
    end,
    view = function(state)
        local mode = state.mode
        local room = { id = "a", kind = "dm", name = "Ada", presence = "online", unread = 3,
            messages = {
                { id = "msg", mine = true, text = if mode == "fresh" then "New snapshot" else "Sensitive content",
                  state = if mode == "fresh" then "read" else "failed",
                  reactions = { { emoji = "👍", count = 2, msg = { post = 1 } } } },
            },
        }
        return chat { id = "chat", mode = "relay", backend = {
            account = if mode == "switch" then "other" else "private-account",
            rooms = if mode == "gone" then {} elseif mode == "duplicate" then { room, room } else { room },
            online = mode ~= "offline",
            actions = if mode == "readonly" then nil else { send = true, react = true, read = true, select = true },
        } }
    end,
}
"#;

fn window(source: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "window-1", id = "shown" } end }"#,
    );
    write(dir.path(), "mods/window-1/main.luau", source);
    dir
}

fn open(dir: &Path, memory: &Memory) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = crate::Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(crate::AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        dir.to_owned(),
    );
    let ws = Workspace::open_for_window(
        roots,
        false,
        Some(Box::new(memory.clone())),
        [("messaging".to_owned(), true)].into(),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let slot = ws.slot(CHAT).unwrap();
    assert!(slot.broken().is_empty(), "{:?}", slot.broken());
    ws.view_tree(CHAT, &|_| true, &|_, _| None).unwrap()
}

fn action(ws: &Workspace, label: &str) -> Action {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| {
            node.local_message
                && !node.disabled
                && (node.name == label
                    || node.name.contains(&format!("{label} "))
                    || node.name.ends_with(&format!(" {label}")))
        })
        .unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(CHAT, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("missing click {label}")
    };
    assert_eq!(owner, CHAT);
    action
}

fn click(ws: &mut Workspace, label: &str) {
    let action = action(ws, label);
    ws.dispatch(CHAT, &action);
}

fn fill(ws: &mut Workspace, label: &str, value: &str) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| node.role == "textbox" && node.name == label)
        .unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
    let Ok(Acting::Fill {
        owner,
        change: Some(msg),
        text,
        ..
    }) = ws.view_act(
        CHAT,
        &|_| true,
        &node.reference,
        &ViewAct::Fill(value.to_owned()),
    )
    else {
        panic!("missing change")
    };
    ws.send(&owner, &owner, Input::message(&msg, &text));
}

fn events(ws: &Workspace) -> Vec<Data> {
    let parent = ws.slot(WINDOW).unwrap().state().unwrap().unwrap();
    let Some(Data::List(list)) = parent.get("events") else {
        return vec![];
    };
    list.clone()
}

#[test]
fn local_channel_dm_and_thread_drafts_reopen_independently() {
    let dir = window(LOCAL);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    fill(&mut ws, "Message #design", "Channel draft");
    click(&mut ws, "Reply");
    fill(&mut ws, "Reply to Mia", "Thread draft");
    click(&mut ws, "Ana");
    click(&mut ws, "Mark read");
    fill(&mut ws, "Message Ana", "Direct draft");
    ws.flush();
    drop(ws);
    let mut ws = open(dir.path(), &memory);
    let text = tree(&ws).lines();
    assert!(
        text.contains("Direct draft")
            && !text.contains("Thread draft")
            && !text.contains("2 unread"),
        "{text}"
    );
    click(&mut ws, "Save locally");
    let text = tree(&ws).lines();
    assert!(
        text.contains("Local only") && !text.contains("Delivered"),
        "{text}"
    );
    click(&mut ws, "design");
    assert!(tree(&ws).lines().contains("Channel draft"));
    click(&mut ws, "Reply");
    assert!(tree(&ws).lines().contains("Thread draft"));
    click(&mut ws, "Save locally");
    click(&mut ws, "Back");
    click(&mut ws, "Save locally");
    ws.flush();
    drop(ws);
    let mut ws = open(dir.path(), &memory);
    let text = tree(&ws).lines();
    assert!(
        text.contains("1 reply")
            && text.contains("Channel draft")
            && !text.contains("Thread draft"),
        "{text}"
    );
    fill(&mut ws, "Find in conversation", "thread draft");
    click(&mut ws, "View thread");
    assert!(tree(&ws).lines().contains("Review [A]"));
    assert!(ws.take_outbox().iter().all(|(_, from, _)| from != CHAT));
}

#[test]
fn local_creation_reaction_toggle_and_literal_filters() {
    let dir = window(LOCAL);
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "Add reaction");
    click(&mut ws, "🎉");
    assert!(tree(&ws).lines().contains("🎉"));
    click(&mut ws, "🎉");
    assert!(!tree(&ws).lines().contains("🎉"));
    fill(&mut ws, "Find in conversation", "[");
    assert!(tree(&ws).lines().contains("Review [A]"));
    click(&mut ws, "Unread");
    assert!(
        !tree(&ws)
            .nodes
            .iter()
            .any(|n| n.local_message && n.name.contains("design"))
    );
    click(&mut ws, "New channel");
    fill(&mut ws, "Channel name", "launch");
    click(&mut ws, "Create");
    fill(&mut ws, "Message #launch", "The plan");
    click(&mut ws, "New contact");
    fill(&mut ws, "Contact name", "Bex");
    click(&mut ws, "Create");
    fill(&mut ws, "Filter conversations", "beX");
    assert!(!tree(&ws).lines().contains("launch"));
    fill(&mut ws, "Filter conversations", "");
    click(&mut ws, "Drafts");
    click(&mut ws, "launch");
    assert!(tree(&ws).lines().contains("The plan"));
}

#[test]
fn controlled_refresh_and_draft_never_publish_or_persist() {
    let dir = window(CONNECTED);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    let text = tree(&ws).lines();
    assert!(
        text.contains("Online") && text.contains("Not delivered"),
        "{text}"
    );
    fill(&mut ws, "Message Ada", "Private draft");
    fill(&mut ws, "Find in conversation", "Private search");
    ws.flush();
    let disk = format!("{:?}", memory.0.borrow().0);
    for secret in [
        "Private draft",
        "Private search",
        "Sensitive content",
        "private-account",
    ] {
        assert!(!disk.contains(secret), "{disk}");
    }
    fill(&mut ws, "Find in conversation", "");
    ws.send(WINDOW, WINDOW, "fresh".into());
    let text = tree(&ws).lines();
    assert!(
        text.contains("New snapshot")
            && text.contains("Read")
            && text.contains("Private draft")
            && !text.contains("Sensitive content"),
        "{text}"
    );
    let send = action(&ws, "Request send");
    for mode in ["offline", "readonly", "duplicate", "gone", "switch"] {
        ws.send(WINDOW, WINDOW, mode.into());
        ws.dispatch(CHAT, &send);
        let text = tree(&ws).lines();
        if mode == "duplicate" {
            assert!(text.contains("distinct id"), "{text}");
        }
        if mode == "switch" {
            assert!(!text.contains("Private draft"), "{text}");
        }
        assert!(events(&ws).is_empty(), "{mode}");
    }
    assert!(ws.take_outbox().iter().all(|(_, from, _)| from != CHAT));
}

#[test]
fn explicit_requests_have_scoped_ids_and_never_fabricate_receipts() {
    let dir = window(CONNECTED);
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "Mark read");
    click(&mut ws, "👍");
    click(&mut ws, "Reply");
    fill(&mut ws, "Reply to You", "Ask first");
    assert_eq!(events(&ws).len(), 2);
    let send = action(&ws, "Request send");
    ws.dispatch(CHAT, &send);
    ws.dispatch(CHAT, &send);
    let log = events(&ws);
    let tags: Vec<_> = log
        .iter()
        .map(|msg| msg.get("messaging").unwrap())
        .collect();
    assert_eq!(
        tags.iter()
            .map(|e| e.get("kind").unwrap().as_str().unwrap())
            .collect::<Vec<_>>(),
        ["read", "react", "send"]
    );
    for tag in &tags {
        for (key, expected) in [
            ("workspace", "chat"),
            ("account", "private-account"),
            ("conversation", "a"),
        ] {
            assert_eq!(tag.get(key).and_then(Data::as_str), Some(expected));
        }
    }
    assert_eq!(tags[1].get("emoji").and_then(Data::as_str), Some("👍"));
    assert_eq!(tags[2].get("reply_to").and_then(Data::as_str), Some("msg"));
    assert_eq!(
        tags[2].get("text").and_then(Data::as_str),
        Some("Ask first")
    );
    let text = tree(&ws).lines();
    assert!(
        !text.contains("Ask first")
            && !text.contains("Delivered")
            && text.contains("Send requested"),
        "{text}"
    );
}

const MANY: &str = r#"
local chat = use "messaging-workspace"
local rooms = { { id = "work", name = "work", kind = "channel", messages = {} } }
for n = 1, 360 do
    table.insert(rooms[1].messages, { id = tostring(n), text = `Post {n}.`, author = "Sam" })
end
return mod { view = function() return chat { id = "chat", rooms = rooms } end }
"#;

#[test]
fn history_work_is_bounded_but_early_messages_are_searchable() {
    let dir = window(MANY);
    let mut ws = open(dir.path(), &Memory::default());
    let page = tree(&ws);
    assert!(!page.truncated && page.nodes.len() < 250);
    assert!(page.lines().contains("Post 360.") && !page.lines().contains("Post 1."));
    click(&mut ws, "Older");
    assert!(!tree(&ws).lines().contains("Post 360."));
    click(&mut ws, "Newer");
    fill(&mut ws, "Find in conversation", "post 1.");
    assert!(tree(&ws).lines().contains("Post 1."));
}

#[test]
#[ignore = "manual cost of editing and filtering a full local history"]
fn messaging_cost() {
    let dir = window(MANY);
    let mut ws = open(dir.path(), &Memory::default());
    for op in ["draft", "find"] {
        let mut samples = Vec::new();
        for n in 0..40 {
            let msg = Data::map([
                (op, true.into()),
                ("epoch", Data::Integer(0)),
                ("value", ["p", "po", "post 1.", ""][n % 4].into()),
            ]);
            let start = Instant::now();
            ws.send(CHAT, CHAT, msg);
            samples.push(start.elapsed());
        }
        samples.sort();
        println!(
            "{op} median {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
        assert!(tree(&ws).lines().contains("Post 360."));
    }
}

#[test]
fn even_the_parent_cannot_press_send_for_the_user() {
    let dir = window(CONNECTED);
    let mut ws = open(dir.path(), &Memory::default());
    fill(&mut ws, "Message Ada", "Hold for approval");
    let Action::Send { msg, .. } = action(&ws, "Request send") else {
        panic!("expected a local button");
    };
    ws.send(WINDOW, CHAT, msg);
    assert!(events(&ws).is_empty());
    let problems = ws.problems();
    assert!(
        problems
            .iter()
            .any(|(who, err)| *who == WINDOW && err.to_string().contains("guarded")),
        "{problems:?}"
    );
}

#[test]
fn documented_reader_tracks_chorus_and_never_sends() {
    let guide = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/simple/messaging.md"),
    )
    .unwrap();
    let source = guide
        .rsplit_once("```luau\n")
        .unwrap()
        .1
        .split_once("\n```")
        .unwrap()
        .0;
    let dir = window(source);
    let mut ws = open(dir.path(), &Memory::default());
    let reader = "window-1#shown/messaging-workspace#chorus-reader";
    for name in ["room1", "room2"] {
        ws.set_host(
            "chorus",
            Data::map([
                ("available", true.into()),
                (
                    "channel",
                    Data::map([("name", name.into()), ("id", name.into())]),
                ),
                (
                    "messages",
                    Data::List(vec![Data::map([
                        ("entry", "message".into()),
                        ("id", "post".into()),
                        ("author", "Jo".into()),
                        ("body", format!("Hello {name}").into()),
                        ("token", "ignored".into()),
                    ])]),
                ),
            ]),
        );
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let text = ws
            .view_tree(reader, &|_| true, &|_, _| None)
            .unwrap()
            .lines();
        assert!(
            text.contains(&format!("Hello {name}")) && text.contains("Read-only snapshot"),
            "{text}"
        );
        assert!(
            !text.contains("Request send") && !text.contains("ignored"),
            "{text}"
        );
    }
    assert!(
        ws.take_outbox()
            .iter()
            .all(|(_, from, _)| from != reader && from != WINDOW)
    );
}

#[test]
fn read_only_selection_does_not_emit_and_stale_clicks_do_not_cross_accounts() {
    let dir = window(CONNECTED);
    let mut ws = open(dir.path(), &Memory::default());
    fill(&mut ws, "Message Ada", "First identity");
    let old = action(&ws, "Request send");
    ws.send(WINDOW, WINDOW, "switch".into());
    fill(&mut ws, "Message Ada", "Second identity");
    ws.dispatch(CHAT, &old);
    assert!(events(&ws).is_empty());
    assert!(tree(&ws).lines().contains("Second identity"));
    ws.send(WINDOW, WINDOW, "readonly".into());
    click(&mut ws, "Ada");
    assert!(events(&ws).is_empty());
    ws.send(WINDOW, WINDOW, "fresh".into());
    click(&mut ws, "Ada");
    let log = events(&ws);
    let [event] = log.as_slice() else {
        panic!("{log:?}")
    };
    let tag = event.get("messaging").unwrap();
    assert_eq!(tag.get("kind").and_then(Data::as_str), Some("select"));
    assert_eq!(tag.get("conversation").and_then(Data::as_str), Some("a"));
    assert!(tag.get("text").is_none());
}
