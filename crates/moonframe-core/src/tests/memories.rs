//! `memories`, the brain button's panel, and `memory-lines`, what a chat
//! recalled and saved.
use super::*;

const PANEL: &str = "shell/memories#memories";
const LINES: &str = "shell/memory-lines#lines";

fn memory(id: &str, text: &str, pinned: bool, window: Option<&str>) -> Data {
    let mut fields = vec![
        ("id", id.into()),
        ("text", text.into()),
        ("every", false.into()),
        ("pinned", pinned.into()),
    ];
    if let Some(window) = window {
        fields.extend([("agent", "claude".into()), ("window", window.into())]);
    }
    Data::map(fields)
}

fn published(list: Vec<Data>) -> Data {
    Data::map([
        ("available", true.into()),
        ("tools", true.into()),
        ("count", i64::try_from(list.len()).unwrap().into()),
        ("list", Data::List(list)),
    ])
}

fn app(dir: &Path) -> Workspace {
    write(
        dir,
        "main.luau",
        r#"
local memories = use "memories"
local memory_lines = use "memory-lines"
return mod { view = function(state, app)
    return ui.column {
        memories { id = "memories", memories = app.memories, titles = { ["window-3"] = "Three days in Lisbon" }, name = "Simple" },
        memory_lines { id = "lines", memories = app.memories, calls = {
            { id = "a", title = "mcp__moonframe-memories__memory_search", status = "done", detail = "- Trains\n[memories 1 99]" },
            { id = "b", title = "mcp__moonframe-memories__memory_add", status = "done", detail = "Remembered.\n[memories 2]" },
        } },
    }
end }
"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let ws = Workspace::open(crate::Roots::new([root, dir.to_owned()]), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

fn shown(ws: &Workspace, slot: &str) -> String {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    format!("{:?}", ws.slot(slot).unwrap().view().unwrap())
}

/// What the provider is asked as `slot` gets `msg`.
fn asks(ws: &mut Workspace, slot: &str, msg: Data) -> Vec<Data> {
    ws.send(slot, slot, msg);
    let mut out = ws.take_outbox();
    out.retain(|(to, ..)| to == "memories");
    out.into_iter().map(|(_, _, msg)| msg).collect()
}

fn answer(reply: &str, more: Vec<(&'static str, Data)>) -> Data {
    let mut fields = vec![("reply", reply.into()), ("action", reply.into())];
    fields.extend(more);
    Data::map(fields)
}

#[test]
fn the_panel_lists_searches_and_changes_memories() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    assert!(
        !shown(&ws, PANEL).contains("brain"),
        "no provider, no button"
    );
    let mut list = vec![memory("1", "No mushrooms", true, None)];
    for n in 2..12 {
        list.push(memory(
            &n.to_string(),
            &format!("Fact {n}."),
            false,
            Some("window-3"),
        ));
    }
    ws.set_host("memories", published(list));
    assert!(shown(&ws, PANEL).contains("brain"));

    let looked = asks(&mut ws, PANEL, "toggle".into());
    assert!(looked[0].get("look").is_some());
    let view = shown(&ws, PANEL);
    for text in [
        "Told to every new chat",
        "No mushrooms",
        "You wrote it",
        "Three days in Lisbon",
        "Fact 2.",
        "Show all",
    ] {
        assert!(view.contains(text), "{text}");
    }
    assert!(!view.contains("Fact 11."), "the newest few, first");
    asks(&mut ws, PANEL, "all".into());
    assert!(shown(&ws, PANEL).contains("Fact 11."));

    // A search shows what the provider found, unless more was typed since.
    let query = |words: &str| Data::map([("msg", "query".into()), ("value", words.into())]);
    let found = |words: &str, id: &str| {
        answer("search", vec![
            ("ok", true.into()),
            ("search", words.into()),
            (
                "found",
                Data::List(vec![memory(id, &format!("Fact {id}."), false, None)]),
            ),
        ])
    };
    assert_eq!(
        asks(&mut ws, PANEL, query("seven"))[0].get("search"),
        Some(&"seven".into())
    );
    asks(&mut ws, PANEL, found("sev", "3"));
    assert!(shown(&ws, PANEL).contains("No mushrooms"));
    asks(&mut ws, PANEL, found("seven", "7"));
    let view = shown(&ws, PANEL);
    assert!(view.contains("Fact 7.") && !view.contains("No mushrooms"));
    asks(&mut ws, PANEL, query(""));

    // Edited in place, and kept open with the reason when refused.
    asks(&mut ws, PANEL, Data::map([("edit", "2".into())]));
    let save = Data::map([("msg", "save".into()), ("value", "Fact two.".into())]);
    let saved = asks(&mut ws, PANEL, save);
    assert_eq!(saved[0].get("change"), Some(&"2".into()));
    assert_eq!(saved[0].get("text"), Some(&"Fact two.".into()));
    asks(
        &mut ws,
        PANEL,
        answer("save", vec![
            ("ok", false.into()),
            ("error", "That looks like a secret.".into()),
        ]),
    );
    let view = shown(&ws, PANEL);
    assert!(view.contains("That looks like a secret.") && view.contains("Cancel"));
    asks(&mut ws, PANEL, answer("save", vec![("ok", true.into())]));
    assert!(!shown(&ws, PANEL).contains("Cancel"));

    let pin = Data::map([("pin", "2".into()), ("on", true.into())]);
    assert_eq!(
        asks(&mut ws, PANEL, pin)[0].get("pinned"),
        Some(&true.into())
    );
    let forgot = asks(&mut ws, PANEL, Data::map([("forget", "1".into())]));
    assert_eq!(forgot[0].get("forget"), Some(&"1".into()));
    assert!(shown(&ws, PANEL).contains("Forgot: No mushrooms"));
    assert_eq!(
        asks(&mut ws, PANEL, "undo".into())[0].get("restore"),
        Some(&"1".into())
    );
}

#[test]
fn the_button_waits_for_a_memory_and_marks_what_agents_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    let own = || memory("1", "No mushrooms", true, None);
    let saved = |id: &str| memory(id, "Small hotels.", false, Some("window-3"));
    ws.set_host("memories", published(Vec::new()));
    assert!(!shown(&ws, PANEL).contains("brain"), "nothing remembered");

    // What the user wrote is no news to them.
    ws.set_host("memories", published(vec![own()]));
    let view = shown(&ws, PANEL);
    assert!(view.contains("brain") && !view.contains(" new\""));
    ws.set_host("memories", published(vec![own(), saved("3"), saved("2")]));
    assert!(shown(&ws, PANEL).contains("Memories, 2 new"));

    // Seen once the panel was open, with what came while it was.
    asks(&mut ws, PANEL, "toggle".into());
    assert!(!shown(&ws, PANEL).contains(" new\""));
    ws.set_host("memories", published(vec![own(), saved("4"), saved("3")]));
    asks(&mut ws, PANEL, "toggle".into());
    assert!(!shown(&ws, PANEL).contains(" new\""));
    ws.set_host("memories", published(vec![own(), saved("5"), saved("4")]));
    assert!(shown(&ws, PANEL).contains("Memories, 1 new"));

    // The last one forgotten leaves the panel up, for its Undo.
    asks(&mut ws, PANEL, "toggle".into());
    ws.set_host("memories", published(Vec::new()));
    assert!(shown(&ws, PANEL).contains("brain"));
    asks(&mut ws, PANEL, "toggle".into());
    assert!(!shown(&ws, PANEL).contains("brain"));
}

#[test]
fn a_chat_says_what_it_recalled_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    let both = || {
        published(vec![
            memory("1", "Trains, not flights.", false, None),
            memory("2", "Small hotels.", false, Some("window-3")),
        ])
    };
    ws.set_host("memories", both());
    let view = shown(&ws, LINES);
    // One found is gone since.
    assert!(view.contains("Recalled 1 memory") && view.contains("Remembered: Small hotels."));
    assert!(!view.contains("Trains"), "folded");
    asks(&mut ws, LINES, "fold".into());
    assert!(shown(&ws, LINES).contains("Trains, not flights."));

    let undone = asks(&mut ws, LINES, Data::map([("undo", "2".into())]));
    assert_eq!(undone[0].get("forget"), Some(&"2".into()));
    ws.set_host(
        "memories",
        published(vec![memory("1", "Trains, not flights.", false, None)]),
    );
    let view = shown(&ws, LINES);
    assert!(view.contains("Forgotten") && view.contains("Remember it again"));
    let back = asks(&mut ws, LINES, Data::map([("redo", "2".into())]));
    assert_eq!(back[0].get("restore"), Some(&"2".into()));
    ws.set_host("memories", both());
    assert!(shown(&ws, LINES).contains("Remembered: Small hotels."));
}

#[test]
fn a_group_of_only_memory_calls_is_only_their_lines() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"
local tool_group = use "tool-group"
local function call(title, status)
    return { type = "tool", id = title, kind = "other", title = title, status = status or "done", detail = "[memories 1]", files = {}, steps = 0 }
end
local search = call "mcp__moonframe-memories__memory_search"
local function group(key, items)
    return tool_group { chat = "c", open = true, memories = { list = {} }, group = { key = key, title = "Group " .. key, status = "done", count = #items, files = {}, items = items } }
end
return mod { view = function()
    return ui.column {
        group("only", { call "ToolSearch", search }),
        group("mixed", { search, call "Read notes.md" }),
        group("refused", { call("mcp__moonframe-memories__memory_add", "failed") }),
    }
end }
"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let ws = Workspace::open(crate::Roots::new([root, dir.path().to_owned()]), false);
    let view = shown(&ws, "shell");
    assert!(!view.contains("Group only"));
    assert!(view.contains("Group mixed") && view.contains("Read notes.md"));
    // One that failed is a call like any other.
    assert!(view.contains("Group refused"));
    for (group, drawn) in [("only", true), ("mixed", true), ("refused", false)] {
        let lines = ws.slot(&format!("shell/memory-lines#memories-c-{group}"));
        assert_eq!(lines.is_some(), drawn, "{group}");
    }
}

#[test]
fn what_an_agent_saves_is_asked_whole_in_the_chat_and_the_panel() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    let waits = |waiting: bool| {
        let mut one = memory("2", "Small hotels.", false, Some("window-3"));
        if let Data::Map(fields) = &mut one {
            fields.insert("waiting".to_owned(), waiting.into());
        }
        published(vec![one])
    };
    ws.set_host("memories", waits(true));
    asks(&mut ws, PANEL, "toggle".into());
    let keep = || Data::map([("keep", "2".into())]);
    for slot in [LINES, PANEL] {
        assert!(shown(&ws, slot).contains("Small hotels."), "{slot}");
        let sent = asks(&mut ws, slot, keep());
        assert_eq!(sent[0].get("keep"), Some(&"2".into()), "{slot}");
    }
    assert!(shown(&ws, PANEL).contains("For you to keep"));
    let view = shown(&ws, LINES);
    assert!(
        view.contains("Remember this for later chats in this app?")
            && !view.contains("Remembered:")
    );
    // Keeping a correction forgets another, which may be for every app.
    let mut corrects = memory("2", "Small hotels.", false, Some("window-3"));
    if let Data::Map(fields) = &mut corrects {
        fields.insert("waiting".to_owned(), true.into());
        fields.insert("instead".to_owned(), "Big hotels.".into());
        fields.insert("every".to_owned(), true.into());
    }
    ws.set_host("memories", published(vec![corrects]));
    for (slot, scope) in [(LINES, "in every app?"), (PANEL, "Every app")] {
        let view = shown(&ws, slot);
        assert!(
            view.contains("Instead of: Big hotels.") && view.contains(scope),
            "{slot}"
        );
    }
    ws.set_host("memories", waits(false));
    assert!(!shown(&ws, PANEL).contains("For you to keep"));
    assert!(shown(&ws, LINES).contains("Remembered: Small hotels."));
}

#[test]
fn memories_too_old_to_be_listed_are_found_and_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    // Three there are, and one is listed.
    let few = |revision: i64| {
        let mut few = published(vec![memory("7", "Newest.", false, None)]);
        if let Data::Map(fields) = &mut few {
            fields.insert("count".to_owned(), 3.into());
            fields.insert("revision".to_owned(), revision.into());
        }
        few
    };
    ws.set_host("memories", few(1));
    let asked = ws.take_outbox();
    let (_, from, msg) = asked
        .iter()
        .find(|(_, _, msg)| msg.get("get").is_some())
        .unwrap();
    assert_eq!(
        msg.get("get"),
        Some(&Data::List(vec!["1".into(), "99".into(), "2".into()]))
    );
    assert!(!shown(&ws, LINES).contains("Forgotten"), "not known yet");
    let found = vec![
        memory("1", "Trains, not flights.", false, None),
        memory("2", "Small hotels.", false, None),
    ];
    let from = from.clone();
    ws.send(
        "provider:memories",
        &from,
        answer("get", vec![
            ("ok", true.into()),
            ("found", Data::List(found)),
            ("asked", msg.get("get").unwrap().clone()),
        ]),
    );
    let view = shown(&ws, LINES);
    assert!(view.contains("Recalled 1 memory") && view.contains("Remembered: Small hotels."));

    // The panel shows one found that is not listed, and edits it.
    asks(&mut ws, PANEL, "toggle".into());
    let query = Data::map([("msg", "query".into()), ("value", "old".into())]);
    asks(&mut ws, PANEL, query);
    let old = vec![memory("1", "Trains, not flights.", false, None)];
    let found = answer("search", vec![
        ("ok", true.into()),
        ("search", "old".into()),
        ("found", Data::List(old)),
    ]);
    asks(&mut ws, PANEL, found);
    assert!(shown(&ws, PANEL).contains("Trains, not flights."));
    asks(&mut ws, PANEL, Data::map([("edit", "1".into())]));
    assert!(shown(&ws, PANEL).contains("Cancel"));
    // Once any changed, wherever that was, both ask anew.
    ws.take_outbox();
    ws.set_host("memories", few(1));
    assert!(ws.take_outbox().is_empty(), "nothing changed");
    ws.set_host("memories", few(2));
    let asked = ws.take_outbox();
    let search = |msg: &Data| msg.get("search") == Some(&"old".into());
    assert!(asked.iter().any(|(_, _, msg)| search(msg)));
    let (_, from, msg) = asked
        .iter()
        .find(|(_, _, msg)| msg.get("get").is_some())
        .unwrap();
    assert!(
        shown(&ws, LINES).contains("Small hotels."),
        "until answered"
    );
    let gone = answer("get", vec![
        ("ok", true.into()),
        ("found", Data::List(Vec::new())),
        ("asked", msg.get("get").unwrap().clone()),
    ]);
    ws.send("provider:memories", from, gone);
    assert!(!shown(&ws, LINES).contains("Small hotels."));
}
