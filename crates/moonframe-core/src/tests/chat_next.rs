//! What an agent suggests sending next, and Auto, in `agent-chat`.
use super::*;

const CHAT: &str = "shell/agent-chat#test";
const NEXT: &str = "shell/agent-chat#test/chat-next#next-c";

/// An app that draws the chat `c` of `app.chat`.
fn app(dir: &Path) -> Workspace {
    write(
        dir,
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod { view = function() return chat { id = "test", chat = "c" } end }
"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut ws = Workspace::open(
        crate::Roots::bundled(root, vec![], crate::AppLayer {
            path: dir.into(),
            keep: vec![],
        }),
        false,
    );
    ws.set_host("chat", service(Data::Nil));
    ws.take_outbox();
    ws
}

fn service(auto: Data) -> Data {
    let steps = Data::List(vec!["Add stops".into(), "Two days".into()]);
    let suggestions = Data::map([("entry", "e2".into()), ("steps", steps)]);
    let view = Data::map([
        ("status", "idle".into()),
        ("accepts", true.into()),
        ("rows", Data::List(Vec::new())),
        ("suggestions", suggestions),
    ]);
    let chat = Data::map([
        ("id", "c".into()),
        ("status", "live".into()),
        ("view", view),
    ]);
    Data::map([
        ("available", true.into()),
        ("chats", Data::List(vec![chat])),
        ("auto", Data::map([("c", auto)])),
    ])
}

/// `service` with a second chat, `d`, which suggests nothing and has no Auto.
fn two(auto: Data) -> Data {
    let Data::Map(mut fields) = service(auto) else {
        panic!("a map")
    };
    let Some(Data::List(chats)) = fields.get_mut("chats") else {
        panic!("chats")
    };
    let mut other = chats[0].clone();
    if let Data::Map(other) = &mut other {
        other.insert("id".to_owned(), "d".into());
        if let Some(Data::Map(view)) = other.get_mut("view") {
            view.remove("suggestions");
        }
    }
    chats.push(other);
    Data::Map(fields)
}

/// What the chips and the band say.
fn said(ws: &Workspace) -> String {
    ws.slot(NEXT)
        .and_then(|slot| slot.view())
        .map(|view| format!("{view:?}"))
        .unwrap_or_default()
}

fn sent(ws: &mut Workspace, key: &str) -> Vec<Data> {
    let sent = ws.take_outbox().into_iter();
    sent.filter_map(|(_, _, msg)| msg.get(key).cloned())
        .collect()
}

#[test]
fn a_click_sends_a_suggestion_once_and_editing_keeps_it_in_the_box() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    let chips = said(&ws);
    assert!(
        chips.contains("Add stops") && chips.contains("1 more"),
        "{chips}"
    );

    let pick = |key: &str| Data::map([(key, "Add stops".into()), ("entry", "e2".into())]);
    ws.send(NEXT, CHAT, pick("edit_next"));
    assert_eq!(sent(&mut ws, "prompt"), []);
    assert!(!said(&ws).contains("1 more"), "a draft puts the chips away");
    ws.send(
        CHAT,
        CHAT,
        Data::map([("msg", "draft".into()), ("value", "".into())]),
    );
    assert!(said(&ws).contains("1 more"));

    ws.send(NEXT, CHAT, pick("suggest"));
    assert_eq!(sent(&mut ws, "prompt"), [Data::from("Add stops")]);
    assert!(!said(&ws).contains("1 more"), "gone before the turn starts");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// The draft of `CHAT` becomes `value`.
fn typed(ws: &mut Workspace, value: &str) {
    let msg = Data::map([("msg", "draft".into()), ("value", value.into())]);
    ws.send(CHAT, CHAT, msg);
}

#[test]
fn a_draft_holds_auto_whether_or_not_it_was_turned_on_here() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    // Another view of the chat may turn it on: only the flips are told.
    for (draft, held) in [("H", vec![true]), ("He", vec![]), ("", vec![false])] {
        typed(&mut ws, draft);
        let held: Vec<Data> = held.into_iter().map(Data::from).collect();
        assert_eq!(sent(&mut ws, "auto_hold"), held, "{draft:?}");
    }
    typed(&mut ws, "H");
    ws.take_outbox();
    ws.send(NEXT, CHAT, Data::map([("auto", true.into())]));
    let on = ws.take_outbox();
    let (_, _, on) = on.first().unwrap();
    assert_eq!(on.get("held"), Some(&Data::from(true)));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_draft_holds_the_chat_that_takes_the_place_of_another() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod {
	init = function() return { chat = "c" } end,
	update = function(state, msg) return { chat = msg } end,
	view = function(state) return chat { id = "test", chat = state.chat } end,
}
"#,
    );
    ws.reload();
    ws.set_host("chat", two(Data::map([("state", "watching".into())])));
    typed(&mut ws, "H");
    ws.take_outbox();
    // Nothing is sent to the composer, which keeps the draft.
    for (old, new) in [("c", "d"), ("d", "c")] {
        ws.send("shell", "shell", new.into());
        let holds: Vec<(Data, Data)> = ws
            .take_outbox()
            .into_iter()
            .filter_map(|(_, _, msg)| {
                Some((msg.get("chat")?.clone(), msg.get("auto_hold")?.clone()))
            })
            .collect();
        assert_eq!(holds, [
            (old.into(), false.into()),
            (new.into(), true.into())
        ]);
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn chips_put_away_in_one_chat_show_in_another() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod {
	init = function() return { chat = "c" } end,
	update = function(state, msg) return { chat = msg } end,
	view = function(state) return chat { id = "test", chat = state.chat } end,
}
"#,
    );
    ws.reload();
    let Data::Map(mut both) = service(Data::Nil) else {
        panic!("a map")
    };
    let Some(Data::List(chats)) = both.get_mut("chats") else {
        panic!("chats")
    };
    let Data::Map(mut other) = chats[0].clone() else {
        panic!("a chat")
    };
    other.insert("id".to_owned(), "d".into());
    chats.push(Data::Map(other));
    ws.set_host("chat", Data::Map(both));
    ws.send(NEXT, CHAT, Data::map([("put_away", "e2".into())]));
    assert_eq!(said(&ws), "", "put away");
    // The answers of two chats have the same keys.
    ws.send("shell", "shell", "d".into());
    let shown = ws.slot("shell/agent-chat#test/chat-next#next-d");
    let shown = format!("{:?}", shown.and_then(|slot| slot.view()));
    assert!(shown.contains("Add stops"), "{shown}");
}

#[test]
fn a_view_that_goes_away_with_its_draft_holds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    write(
        dir.path(),
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod {
	init = function() return { seat = 1 } end,
	update = function(state, msg) return { seat = msg } end,
	view = function(state) return chat { id = `seat-{state.seat}`, chat = "c" } end,
}
"#,
    );
    ws.reload();
    let seat = "shell/agent-chat#seat-1";
    let msg = Data::map([("msg", "draft".into()), ("value", "H".into())]);
    ws.send(seat, seat, msg);
    assert_eq!(sent(&mut ws, "auto_hold"), [Data::from(true)]);
    ws.send("shell", "shell", 2.into());
    let left: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .filter(|(_, _, msg)| msg.get("auto_hold").is_some())
        .collect();
    let gone = Data::map([("auto_hold", false.into()), ("chat", "c".into())]);
    assert_eq!(left, [("chat".to_owned(), seat.to_owned(), gone)]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn auto_is_turned_on_and_says_where_it_stands() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    ws.send(NEXT, CHAT, Data::map([("auto", true.into())]));
    assert_eq!(sent(&mut ws, "auto"), [Data::from(true)]);
    let stage = |state: &str| {
        Data::map([
            ("state", state.into()),
            ("step", "Add stops".into()),
            ("count", 2.into()),
            ("limit", 10.into()),
            ("why", "limit".into()),
        ])
    };
    ws.set_host("chat", service(stage("working")));
    let band = said(&ws);
    assert!(
        band.contains("step 2 of 10") && band.contains("Turn off"),
        "{band}"
    );
    assert!(!band.contains("1 more"), "Auto sends the first itself");
    ws.set_host("chat", service(stage("held")));
    assert!(said(&ws).contains("being written"), "{}", said(&ws));
    ws.set_host("chat", service(stage("stopped")));
    let band = said(&ws);
    assert!(band.contains("Resume") && band.contains("1 more"), "{band}");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn suggestions_fold_into_a_card_where_their_chips_do_not_fit() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    let room = |width: i64| Data::map([("room", true.into()), ("width", width.into())]);

    ws.send(NEXT, NEXT, room(200));
    let card = said(&ws);
    assert!(
        card.contains("Add stops") && card.contains("1 more") && !card.contains("Two days"),
        "{card}"
    );

    ws.send(NEXT, NEXT, Data::map([("open", "e2".into())]));
    let open = said(&ws);
    for words in ["Add stops", "Two days", "Auto", "Put these away"] {
        assert!(open.contains(words), "{words}: {open}");
    }

    ws.send(NEXT, NEXT, room(800));
    let chips = said(&ws);
    assert!(
        chips.contains("Two days") && !chips.contains("chat-next-card"),
        "{chips}"
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// What a chat takes to draw an answer's suggestions as they arrive, where
/// they fit on a line and where they do not. Run by hand:
/// `cargo test --release -p moonframe-core --lib suggestions_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn suggestions_cost() {
    const ROUNDS: usize = 2000;
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path());
    let arrived = |round: usize| {
        let steps = [
            format!("Add a budget in a tab beside the map, take {round}"),
            "Make it two nights".to_owned(),
            "Show places to eat on the way".to_owned(),
        ];
        let suggestions = Data::map([
            ("entry", format!("e{round}").as_str().into()),
            (
                "steps",
                Data::List(steps.iter().map(|step| step.as_str().into()).collect()),
            ),
        ]);
        let mut service = service(Data::Nil);
        if let Data::Map(fields) = &mut service
            && let Some(Data::List(chats)) = fields.get_mut("chats")
            && let Some(Data::Map(chat)) = chats.first_mut()
            && let Some(Data::Map(view)) = chat.get_mut("view")
        {
            view.insert("suggestions".to_owned(), suggestions);
        }
        service
    };
    for (name, width) in [("a wide chat", 900), ("a narrow chat", 320)] {
        let room = Data::map([("room", true.into()), ("width", width.into())]);
        ws.send(NEXT, NEXT, room);
        let mut took = Vec::new();
        for round in 0..ROUNDS + 50 {
            let service = arrived(round);
            let started = std::time::Instant::now();
            ws.set_host("chat", service);
            if round >= 50 {
                took.push(started.elapsed());
            }
        }
        assert!(said(&ws).contains(&format!("take {}", ROUNDS + 49)));
        took.sort();
        let (p50, p95) = (took[ROUNDS / 2], took[ROUNDS * 95 / 100]);
        println!("{name}: p50 {p50:?}, p95 {p95:?}");
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
