//! Simple's command palette (`apps/simple/components/simple-palette`): what it
//! lists, what a pick does, and that nothing is allowed unread.
use {
    super::{
        simple_plugins::{simple, sized},
        *,
    },
    crate::{Request, Room, SHELL},
};

const PALETTE: &str = "shell/simple-palette#palette";

fn choice(id: &str, name: &str, kind: &str) -> Data {
    Data::map([
        ("id", id.into()),
        ("name", name.into()),
        ("kind", kind.into()),
        ("allows", kind.starts_with("allow").into()),
    ])
}

/// A request to act, which only its title says when `tool` is none.
fn request(id: i64, title: &str, tool: Option<&str>) -> Data {
    let options = vec![
        choice("yes", "Allow", "allow_once"),
        choice("ever", "Always Allow", "allow_always"),
        choice("no", "Not Now", "reject_once"),
    ];
    let mut fields = vec![
        ("id", Data::Integer(id)),
        ("title", title.into()),
        ("options", Data::List(options)),
    ];
    fields.extend(tool.map(|tool| ("tool", tool.into())));
    Data::map(fields)
}

fn chat(id: &str, window: u32, title: &str, asks: Option<Data>) -> Data {
    let waiting = asks.is_some();
    let view = Data::map([
        ("status", "idle".into()),
        ("title", title.into()),
        ("permissions", Data::List(asks.into_iter().collect())),
    ]);
    Data::map([
        ("id", id.into()),
        ("owner", SHELL.into()),
        ("cwd", format!("/mods/window-{window}").as_str().into()),
        ("status", "live".into()),
        ("waiting", waiting.into()),
        ("view", view),
    ])
}

fn publish(ws: &mut Workspace, chats: Vec<Data>) {
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("agents", Data::List(vec!["claude".into()])),
        ("cwd", "/mods".into()),
        ("chats", Data::List(chats)),
    ]);
    ws.set_host("chat", service);
    ws.take_outbox();
}

fn with_chats(chats: Vec<Data>) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&[]);
    publish(&mut ws, chats);
    sized(&mut ws, 1100, 700);
    (dir, ws)
}

fn tell(ws: &mut Workspace, msg: Data) {
    ws.send(SHELL, SHELL, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn say(ws: &mut Workspace, msg: Data) {
    ws.send(SHELL, PALETTE, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn typed(ws: &mut Workspace, words: &str) {
    say(
        ws,
        Data::map([("msg", "query".into()), ("value", words.into())]),
    );
}

fn run(ws: &mut Workspace) {
    say(ws, Data::map([("msg", "run".into())]));
}

fn shell(ws: &Workspace) -> Data {
    ws.slot(SHELL).unwrap().state().unwrap().unwrap()
}

fn open(ws: &Workspace) -> bool {
    shell(ws).get("palette").is_some()
}

/// What the list says, in order, and its buttons' labels with what they send.
fn drawn(ws: &Workspace) -> (Vec<String>, Vec<(String, Action)>) {
    fn walk(node: &Node, words: &mut Vec<String>, buttons: &mut Vec<(String, Action)>) {
        match node {
            Node::Text(text) => words.push(text.text.clone()),
            Node::Button(button) => {
                if let Some(action) = &button.action {
                    buttons.push((button.label.to_string(), action.clone()));
                }
            },
            Node::Stack(stack) => {
                (stack.children.iter()).for_each(|child| walk(child, words, buttons));
            },
            Node::Overlay(overlay) => walk(&overlay.content, words, buttons),
            _ => {},
        }
    }
    let (mut words, mut buttons) = (Vec::new(), Vec::new());
    walk(
        ws.slot(PALETTE).unwrap().view().unwrap(),
        &mut words,
        &mut buttons,
    );
    (words, buttons)
}

/// The shown chat's id.
fn current(ws: &Workspace) -> Option<String> {
    let state = shell(ws);
    let n = state.get("current")?.clone();
    let Some(Data::List(chats)) = state.get("chats").cloned() else {
        return None;
    };
    let shown = chats.iter().find(|chat| chat.get("n") == Some(&n))?;
    shown.get("chat").and_then(Data::as_str).map(str::to_owned)
}

fn asked_of_chat(ws: &mut Workspace, key: &str) -> Vec<Data> {
    (ws.take_outbox().into_iter())
        .filter(|(provider, ..)| provider == "chat")
        .filter_map(|(_, _, msg)| msg.get(key).is_some().then_some(msg))
        .collect()
}

fn three() -> Vec<Data> {
    vec![
        chat("a", 1, "Moving checklist", None),
        chat("b", 2, "Invoice sorter", None),
        chat("c", 3, "Birthday dinner", None),
    ]
}

#[test]
fn a_chat_is_found_by_name_and_opened() {
    let (_dir, mut ws) = with_chats(three());
    tell(&mut ws, "palette".into());
    assert!(open(&ws));
    // It asks for the older ones, which only the shell may.
    assert_eq!(asked_of_chat(&mut ws, "history").len(), 1);
    typed(&mut ws, "inv");
    let (words, _) = drawn(&ws);
    assert!(words.contains(&"Invoice sorter".to_owned()), "{words:?}");
    assert!(!words.contains(&"Birthday dinner".to_owned()), "{words:?}");
    // The search stays last.
    let last = words
        .iter()
        .position(|text| text.starts_with("Search messages"));
    let first = words.iter().position(|text| text == "Invoice sorter");
    assert!(first < last, "{words:?}");
    run(&mut ws);
    assert!(!open(&ws));
    assert_eq!(current(&ws).as_deref(), Some("b"));
    // The chat shown is not one to go to.
    tell(&mut ws, "palette".into());
    assert!(!drawn(&ws).0.contains(&"Invoice sorter".to_owned()));
}

#[test]
fn a_number_opens_a_chat_and_the_arrows_pass_the_headings() {
    let (_dir, mut ws) = with_chats(three());
    tell(&mut ws, "palette".into());
    say(&mut ws, Data::map([("number", Data::Integer(2))]));
    assert_eq!(current(&ws).as_deref(), Some("b"));
    tell(&mut ws, "palette".into());
    // Up from the first goes round to the last action, over no heading.
    say(&mut ws, Data::map([("move", Data::Integer(-1))]));
    say(&mut ws, Data::map([("move", Data::Integer(1))]));
    run(&mut ws);
    assert_eq!(current(&ws).as_deref(), Some("a"));
}

#[test]
fn older_chats_come_from_the_provider_once_each() {
    let (_dir, mut ws) = with_chats(three());
    tell(&mut ws, "palette".into());
    let row = |id: &str, window: u32, title: &str, reply: &str| {
        Data::map([
            ("chat", id.into()),
            ("cwd", format!("/mods/window-{window}").as_str().into()),
            ("title", title.into()),
            ("reply", reply.into()),
            ("time", "Yesterday".into()),
        ])
    };
    let rows = vec![
        row("a", 1, "Moving checklist", "The kitchen is on Friday."),
        row("z", 9, "Boiler service", "Book it before May."),
    ];
    tell(
        &mut ws,
        Data::map([
            ("reply", "palette:chats".into()),
            ("ok", true.into()),
            ("rows", Data::List(rows)),
        ]),
    );
    let (words, _) = drawn(&ws);
    let count = |text: &str| words.iter().filter(|word| *word == text).count();
    assert_eq!(count("Moving checklist"), 1, "{words:?}");
    assert_eq!(count("The kitchen is on Friday."), 1, "{words:?}");
    typed(&mut ws, "boil");
    run(&mut ws);
    assert_eq!(current(&ws).as_deref(), Some("z"));
}

/// One made since the page was read leads it; one too old for the page, but
/// still loaded, does not push the recent ones out.
#[test]
fn a_loaded_chat_the_page_lacks_goes_by_its_age() {
    let (_dir, mut ws) = with_chats(vec![
        chat("old", 1, "Old and running", None),
        chat("new", 9, "Just made", None),
    ]);
    tell(&mut ws, "palette".into());
    let rows = (2..=7).map(|n: i64| {
        Data::map([
            ("chat", format!("r{n}").as_str().into()),
            ("cwd", format!("/mods/window-{n}").as_str().into()),
            ("title", format!("Recent {n}").as_str().into()),
        ])
    });
    tell(
        &mut ws,
        Data::map([
            ("reply", "palette:chats".into()),
            ("ok", true.into()),
            ("rows", Data::List(rows.collect())),
        ]),
    );
    let (words, _) = drawn(&ws);
    let at = |text: &str| words.iter().position(|word| word == text);
    assert!(at("Just made") < at("Recent 2"), "{words:?}");
    assert!(at("Just made").is_some(), "{words:?}");
    assert_eq!(at("Old and running"), None, "{words:?}");
    typed(&mut ws, "old and");
    assert_eq!(drawn(&ws).0[0], "Old and running");
}

/// The saved UIs have a search of their own, so the chats take their place.
#[test]
fn a_search_of_the_chats_leaves_the_saved_uis() {
    let (_dir, mut ws) = with_chats(three());
    let shelf = "shell/chat-history#list/saved-uis#saved";
    tell(&mut ws, "show-saved".into());
    assert!(ws.slot(shelf).is_some());
    ws.take_outbox();
    tell(&mut ws, "palette".into());
    typed(&mut ws, "boiler");
    say(&mut ws, Data::map([("pick", "words:search".into())]));
    let search = asked_of_chat(&mut ws, "search");
    assert_eq!(search[0].get("search"), Some(&"boiler".into()));
    assert!(ws.slot(shelf).is_none());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// Earlier Chats opened on a search shows nothing of the one before.
#[test]
fn a_new_search_starts_with_no_earlier_results() {
    let (_dir, mut ws) = with_chats(three());
    let search = |ws: &mut Workspace, words: &str| {
        tell(ws, "palette".into());
        typed(ws, words);
        ws.take_outbox();
        say(ws, Data::map([("pick", "words:search".into())]));
        asked_of_chat(ws, "search").remove(0)
    };
    let list = |ws: &Workspace| format!("{:?}", ws.slot("shell/chat-history#list").unwrap().view());
    let asked = search(&mut ws, "boiler");
    let hit = Data::map([
        ("chat", "z".into()),
        ("cwd", "/mods/window-9".into()),
        ("title", "Boiler service".into()),
        ("found", "boiler".into()),
        ("day", "2026-12-20".into()),
        ("time", "20 Dec".into()),
    ]);
    ws.send(
        "provider:chat",
        SHELL,
        Data::map([
            ("reply", asked.get("id").unwrap().clone()),
            ("ok", true.into()),
            ("seq", asked.get("seq").unwrap().clone()),
            ("hits", Data::List(vec![hit])),
            ("more", false.into()),
        ]),
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(list(&ws).contains("\"1 chat\""));
    tell(&mut ws, "new".into());
    search(&mut ws, "kitchen");
    assert!(!list(&ws).contains("\"1 chat\""));
}

#[test]
fn a_waiting_chat_is_answered_in_place_and_return_only_opens_it() {
    let waits = |id, title: &str| chat("c", 3, "Birthday dinner", Some(request(id, title, None)));
    let mut chats = three();
    chats[2] = waits(7, "Add “Dinner, Saturday 19:30” to your calendar");
    let (_dir, mut ws) = with_chats(chats.clone());
    tell(&mut ws, "palette".into());
    let (words, buttons) = drawn(&ws);
    assert_eq!(words[0], "Needs you", "{words:?}");
    assert_eq!(words[1], "Birthday dinner", "{words:?}");
    let labels: Vec<&str> = buttons.iter().map(|(label, _)| label.as_str()).collect();
    // For good is only given in the chat itself.
    assert_eq!(labels, ["Allow", "Not Now"]);
    ws.take_outbox();
    ws.dispatch(PALETTE, &buttons[0].1);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(asked_of_chat(&mut ws, "answer"), [Data::map([
        ("answer", "c".into()),
        ("permission", Data::Integer(7)),
        ("option", "yes".into()),
    ])]);
    // What it asks right after is not under the same click.
    chats[2] = waits(8, "Email all 12 guests");
    publish(&mut ws, chats);
    let (words, buttons) = drawn(&ws);
    assert!(
        words.contains(&"Email all 12 guests".to_owned()),
        "{words:?}"
    );
    assert!(buttons.is_empty(), "{buttons:?}");
    run(&mut ws);
    assert!(asked_of_chat(&mut ws, "answer").is_empty());
    assert_eq!(current(&ws).as_deref(), Some("c"));
}

#[test]
fn a_request_that_does_not_show_whole_has_no_answers() {
    let long = "x".repeat(201);
    let asks = [
        request(1, "Run a command?", Some("rm -rf build")),
        request(2, &long, None),
    ];
    for ask in asks {
        let (_dir, mut ws) = with_chats(vec![chat("a", 1, "Tidy", Some(ask))]);
        tell(&mut ws, "palette".into());
        let (words, buttons) = drawn(&ws);
        assert!(words.contains(&"Tidy".to_owned()), "{words:?}");
        assert!(buttons.is_empty(), "{buttons:?}");
    }
}

#[test]
fn words_nothing_has_go_to_a_search_or_a_new_chat() {
    let (_dir, mut ws) = with_chats(three());
    tell(&mut ws, "palette".into());
    typed(&mut ws, "the boiler");
    let (words, _) = drawn(&ws);
    assert!(
        words.contains(&"Ask Claude to find it".to_owned()),
        "{words:?}"
    );
    ws.take_outbox();
    run(&mut ws);
    let search = asked_of_chat(&mut ws, "search");
    assert_eq!(search.len(), 1);
    assert_eq!(search[0].get("search"), Some(&"the boiler".into()));
    // Earlier Chats opened the usual way starts with no search again.
    tell(&mut ws, "history".into());
    ws.take_outbox();
    tell(&mut ws, "history".into());
    assert!(asked_of_chat(&mut ws, "search").is_empty());
    // Over the list, which is there already, the words are searched in it.
    tell(&mut ws, "palette".into());
    typed(&mut ws, "the boiler");
    ws.take_outbox();
    run(&mut ws);
    assert_eq!(asked_of_chat(&mut ws, "search").len(), 1);
    // A new chat is asked just what was typed.
    tell(&mut ws, "palette".into());
    typed(&mut ws, "fix the boiler");
    ws.take_outbox();
    say(&mut ws, Data::map([("pick", "words:new".into())]));
    // It is sent once its agent has started.
    assert_eq!(asked_of_chat(&mut ws, "start").len(), 1);
    let seats: String = (1..=4)
        .filter_map(|seat| ws.slot(&format!("shell/agent-chat#talk-{seat}")))
        .map(|slot| format!("{:?}", slot.state()))
        .collect();
    assert!(seats.contains("fix the boiler"), "{seats}");
    assert!(!open(&ws));
}

#[test]
fn what_is_chosen_often_comes_before_its_like() {
    let chats = vec![
        chat("a", 1, "Trip to Rome", None),
        chat("b", 2, "Trip to Oslo", None),
    ];
    let (_dir, mut ws) = with_chats(chats);
    let first = |ws: &mut Workspace| {
        tell(ws, "new".into());
        tell(ws, "palette".into());
        typed(ws, "trip");
        drawn(ws).0[0].clone()
    };
    assert_eq!(first(&mut ws), "Trip to Rome");
    say(&mut ws, Data::map([("pick", "chat:b".into())]));
    assert_eq!(first(&mut ws), "Trip to Oslo");
    // A name that fits much better still leads.
    typed(&mut ws, "rome");
    assert_eq!(drawn(&ws).0[0], "Trip to Rome");
}

#[test]
fn the_palette_offers_to_unmute_after_muting_agent_popups() {
    let (_dir, mut ws) = with_chats(three());
    for (label, muted) in [("Mute Agent Popups", true), ("Unmute Agent Popups", false)] {
        tell(&mut ws, "palette".into());
        typed(&mut ws, "agent popups");
        assert_eq!(drawn(&ws).0[0], label);
        run(&mut ws);
        assert!(!open(&ws));
        assert_eq!(shell(&ws).get("mute_popups"), Some(&muted.into()));
    }
}

#[test]
fn every_menu_action_is_offered_and_the_launcher_gets_its_room_back() {
    let (_dir, mut ws) = with_chats(three());
    let open_chat = Data::map([("chat", "a".into()), ("window", Data::Integer(1))]);
    tell(&mut ws, Data::map([("open", open_chat)]));
    let menus = &ws.menus().to_vec();
    for item in menus.iter().flat_map(|menu| &menu.items) {
        let crate::MenuEntry::Item(item) = item else {
            continue;
        };
        if !item.available {
            continue;
        }
        let label = item.label.clone();
        if label.starts_with("Command Palette") {
            continue;
        }
        tell(&mut ws, "palette".into());
        typed(&mut ws, &label);
        let (words, _) = drawn(&ws);
        assert!(words.contains(&label), "{label}: {words:?}");
        tell(&mut ws, "palette".into());
    }
    // Home is in the header, and no menu.
    tell(&mut ws, "palette".into());
    typed(&mut ws, "home");
    assert_eq!(drawn(&ws).0[0], "Home");
    run(&mut ws);
    assert!(ws.slot("shell/simple-home#home").is_some());
    let (_dir, mut ws) = simple(&[]);
    sized(&mut ws, 680, 184);
    ws.take_requests();
    tell(&mut ws, "palette".into());
    say(&mut ws, Data::map([("msg", "close".into())]));
    let grown: Vec<Room> = (ws.take_requests().into_iter())
        .filter_map(|(_, asked)| match asked {
            Request::Grow(room) => Some(room),
            _ => None,
        })
        .collect();
    assert!(
        matches!(grown[..], [Room::AtLeast { .. }, Room::Back]),
        "{grown:?}"
    );
    // A menu's shortcut works over it, and closes it.
    tell(&mut ws, "palette".into());
    tell(&mut ws, "history".into());
    assert!(!open(&ws));
}
