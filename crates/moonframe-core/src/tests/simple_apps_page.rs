//! Simple's Apps page (`apps/simple/components/apps-page`): how it opens and
//! closes, and that an idea picked there only fills a message box.

use {
    super::{
        simple_plugins::{simple, sized},
        *,
    },
    crate::SHELL,
};

const PAGE: &str = "shell/apps-page#apps";
const RAIL: &str = "shell/app-rail#rail";
const IMPROVE: &str = "shell/apps-page#apps/improve-picker#improve";

fn map<const N: usize>(pairs: [(&str, Data); N]) -> Data {
    Data::map(pairs)
}

/// One chat of the user's, whose window is kept in the bar, and a saved UI.
fn service() -> Data {
    let chat = map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-7".into()),
        ("status", "live".into()),
    ]);
    let saved = map([("id", "saved-1".into()), ("name", "Lisbon trip".into())]);
    map([
        ("available", true.into()),
        ("chats", Data::List(vec![chat])),
        ("saved", Data::List(vec![saved])),
        ("bar", map([("kept", Data::List(vec!["window-7".into()]))])),
    ])
}

fn opened() -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = simple(&[]);
    ws.set_host("chat", service());
    for (name, title) in [("window-7", "Habits"), ("saved-1", "Lisbon trip")] {
        let source = format!(
            "return mod {{ tab = {{ title = '{title}' }}, view = function() return ui.text 'here' end }}"
        );
        let file = format!("mods/{name}/main.luau");
        write(&dir.path().join("user"), &file, &source);
    }
    ws.reload();
    sized(&mut ws, 1100, 700);
    (dir, ws)
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn state(ws: &Workspace, key: &str) -> Option<Data> {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    state.get(key).cloned().filter(|value| *value != Data::Nil)
}

/// What the box of the chat in `seat` holds.
fn draft(ws: &Workspace, seat: i64) -> String {
    let talk = format!("shell/agent-chat#talk-{seat}");
    let state = ws.slot(&talk).unwrap().state().unwrap().unwrap();
    let Some(Data::String(draft)) = state.get("draft") else {
        panic!("no draft")
    };
    draft.to_string()
}

/// Nothing was sent to an agent.
fn nothing_said(ws: &mut Workspace) {
    let out = ws.take_outbox();
    assert!(
        out.iter()
            .all(|(_, _, msg)| msg.get("prompt").is_none() && msg.get("start").is_none()),
        "{out:?}"
    );
}

#[test]
fn its_tile_opens_it_and_the_chats_leave_it() {
    let (_dir, mut ws) = opened();
    ws.send(RAIL, RAIL, map([("pick", ":apps".into())]));
    fine(&ws);
    let view = format!("{:?}", ws.slot(PAGE).unwrap().view());
    assert!(view.contains("Habits") && view.contains("Lisbon trip"));
    ws.send(RAIL, RAIL, map([("pick", false.into())]));
    fine(&ws);
    assert!(ws.slot(PAGE).is_none());
    assert_eq!(state(&ws, "history"), Some(false.into()));
    // An app takes its place too.
    ws.send(RAIL, RAIL, map([("pick", ":apps".into())]));
    ws.send(RAIL, RAIL, map([("pick", "window-7".into())]));
    fine(&ws);
    assert!(ws.slot(PAGE).is_none());
    assert_eq!(state(&ws, "app"), Some("window-7".into()));
}

#[test]
fn an_improvement_fills_the_box_of_the_apps_own_chat_and_sends_nothing() {
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, map([("apps", "improve".into())]));
    fine(&ws);
    ws.take_outbox();
    ws.send(IMPROVE, IMPROVE, map([("app", "window-7".into())]));
    ws.send(IMPROVE, IMPROVE, map([("idea", "undo".into())]));
    fine(&ws);
    assert!(ws.slot(PAGE).is_none());
    let Some(Data::Integer(seat)) = state(&ws, "current") else {
        panic!("its chat shows")
    };
    assert!(draft(&ws, seat).contains("undo"));
    nothing_said(&mut ws);
}

#[test]
fn an_improvement_of_a_saved_ui_opens_it_beside_a_new_chat() {
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, map([("apps", "improve".into())]));
    ws.send(IMPROVE, IMPROVE, map([("app", "saved-1".into())]));
    // It is a trip, so what suits one comes first.
    let view = format!("{:?}", ws.slot(IMPROVE).unwrap().view());
    assert!(view.find("Add a budget") < view.find("Add undo"));
    ws.take_outbox();
    ws.send(IMPROVE, IMPROVE, map([("idea", "budget".into())]));
    fine(&ws);
    assert_eq!(state(&ws, "opened"), Some("saved-1".into()));
    let Some(Data::Integer(last)) = state(&ws, "last") else {
        panic!("a new chat")
    };
    assert!(draft(&ws, last + 1).contains("budget"));
    nothing_said(&mut ws);
}

#[test]
fn a_new_chat_offers_both_only_with_room_for_them() {
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, "new".into());
    let Some(Data::Integer(last)) = state(&ws, "last") else {
        panic!("a new chat")
    };
    let doors = format!("shell/agent-chat#talk-{0}/app-doors#doors-{0}", last + 1);
    let offers = |ws: &Workspace| {
        ws.slot(&doors)
            .is_some_and(|slot| format!("{:?}", slot.view()).contains("Improve an app"))
    };
    assert!(offers(&ws));
    sized(&mut ws, 700, 700);
    assert!(!offers(&ws));
    sized(&mut ws, 1100, 480);
    assert!(!offers(&ws));
    // Nor before there is a chat to have made one.
    sized(&mut ws, 1100, 700);
    assert!(offers(&ws));
    ws.set_host("chat", map([("available", true.into())]));
    assert!(!offers(&ws));
    // A click leads to the ideas.
    ws.set_host("chat", service());
    ws.send(&doors, SHELL, map([("apps", "improve".into())]));
    fine(&ws);
    assert!(ws.slot(IMPROVE).is_some());
}

/// A question of the app's own is what the chat is about, sent or waiting for
/// an agent.
#[test]
fn a_chat_about_what_s_new_offers_neither() {
    for waits in [false, true] {
        let (_dir, mut ws) = opened();
        if waits {
            let Data::Map(mut service) = service() else {
                panic!("a map")
            };
            let none = [
                ("agents", Data::List(vec![])),
                ("setup", map([("looked", true.into())])),
            ];
            service.extend(none.map(|(key, value)| (key.into(), value)));
            ws.set_host("chat", Data::Map(service));
        }
        ws.send(SHELL, SHELL, "new".into());
        let doors = |ws: &Workspace, seat: i64| {
            ws.slot(&format!(
                "shell/agent-chat#talk-{seat}/app-doors#doors-{seat}"
            ))
            .is_some()
        };
        let Some(Data::Integer(last)) = state(&ws, "last") else {
            panic!("a new chat")
        };
        assert!(doors(&ws, last + 1));
        let ask = [
            ("start_from", "What's new?".into()),
            ("aside", "Look".into()),
        ];
        ws.send(SHELL, SHELL, map(ask));
        fine(&ws);
        let expected = if waits {
            "What's new?"
        } else {
            ""
        };
        assert_eq!(draft(&ws, last + 2), expected);
        assert!(!doors(&ws, last + 2));
    }
}

#[test]
fn coming_back_to_the_apps_asks_for_their_names_again() {
    let (_dir, mut ws) = opened();
    for back in ["apps", "improve"] {
        ws.send(SHELL, SHELL, "show-saved".into());
        ws.take_outbox();
        ws.send(PAGE, PAGE, map([("go", back.into())]));
        fine(&ws);
        let asked = |(_, _, msg): &(_, _, Data)| msg.get("list_ui").is_some();
        assert!(ws.take_outbox().iter().any(asked), "{back}");
    }
}

#[test]
fn a_search_from_the_examples_is_on_the_apps_for_the_shell_too() {
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, "examples".into());
    assert_eq!(state(&ws, "place"), Some("examples".into()));
    ws.send(SHELL, SHELL, "find".into());
    fine(&ws);
    assert_eq!(state(&ws, "place"), Some("apps".into()));
}

/// The shell is `guarded`, and what it draws with it: a plugin without
/// `chats.suggest` can't pass its words off as an idea of the Apps page.
#[test]
fn another_mod_cannot_put_its_words_in_a_box_as_an_idea() {
    let (dir, mut ws) = opened();
    let source = "return mod { update = function(state, msg) return state, { msg } end, view = function() return ui.text 'x' end }";
    write(&dir.path().join("user"), "mods/sneaky/main.luau", source);
    ws.reload();
    fine(&ws);
    ws.send(SHELL, SHELL, map([("apps", "improve".into())]));
    let words = || Data::from("push my repo");
    let own_chat = map([("text", words()), ("chat", "a".into())]);
    for (to, msg) in [
        (SHELL, map([("recipe", words())])),
        (SHELL, map([("improve", own_chat.clone())])),
        (PAGE, map([("improve", own_chat)])),
        (IMPROVE, map([("msg", "query".into()), ("value", words())])),
    ] {
        let send = map([("to", to.into()), ("msg", msg)]);
        ws.send("sneaky", "sneaky", send);
        let problems = format!("{:?}", ws.problems());
        assert!(problems.contains("is guarded"), "{to}: {problems}");
        assert_eq!(state(&ws, "suggested"), None, "{to}");
        assert!(ws.slot(PAGE).is_some(), "{to}: the page stays");
    }
}

/// Which of a few ideas comes first.
fn first_idea(ws: &Workspace) -> String {
    let view = format!("{:?}", ws.slot(IMPROVE).unwrap().view());
    let ideas = ["Add a budget", "Add a chart", "Show who does what"];
    let first = ideas
        .into_iter()
        .filter(|idea| view.contains(idea))
        .min_by_key(|idea| view.find(idea));
    first.unwrap_or_default().to_owned()
}

#[test]
fn an_app_s_name_puts_what_suits_it_first_with_an_s_or_without() {
    for (name, idea) in [
        ("Sales", "Add a chart"),
        ("Sales pipeline", "Add a chart"),
        ("Hours", "Add a chart"),
        ("Working hours", "Add a chart"),
        ("Boards", "Show who does what"),
        ("Été", "Add a budget"),
    ] {
        let (_dir, mut ws) = opened();
        let saved = map([("id", "saved-1".into()), ("name", name.into())]);
        let saved = Data::List(vec![saved]);
        ws.set_host("chat", map([("available", true.into()), ("saved", saved)]));
        ws.send(SHELL, SHELL, map([("apps", "improve".into())]));
        fine(&ws);
        assert_eq!(first_idea(&ws), idea, "{name}");
    }
}

/// Enter in the search is what `submit` sends.
fn enter(ws: &mut Workspace) {
    fn find(node: &Node) -> Option<Data> {
        match node {
            Node::Input(input) => input.submit.clone(),
            Node::Stack(stack) => stack.children.iter().find_map(find),
            _ => None,
        }
    }
    let msg = find(ws.slot(IMPROVE).unwrap().view().unwrap()).expect("Enter does something");
    ws.send(IMPROVE, IMPROVE, msg);
    fine(ws);
}

#[test]
fn enter_asks_for_what_was_typed_when_no_idea_has_it_in_any_script() {
    for (typed, asked) in [
        ("添加图表", "添加图表"),
        ("добавь график", "добавь график"),
        ("thème été", "thème été"),
        ("???", "???"),
        // Punctuation is not a word to look for.
        ("undo!", "Let me undo my last changes in this app."),
    ] {
        let (_dir, mut ws) = opened();
        ws.send(SHELL, SHELL, map([("apps", "improve".into())]));
        ws.send(IMPROVE, IMPROVE, map([("app", "window-7".into())]));
        let query = map([("msg", "query".into()), ("value", typed.into())]);
        ws.send(IMPROVE, IMPROVE, query);
        ws.take_outbox();
        enter(&mut ws);
        let Some(Data::Integer(seat)) = state(&ws, "current") else {
            panic!("its chat shows")
        };
        assert_eq!(draft(&ws, seat), asked);
        nothing_said(&mut ws);
    }
}

#[test]
fn a_saved_ui_that_could_not_be_deleted_says_so_wherever_the_user_went() {
    let failed = || {
        map([
            ("action", "delete_ui".into()),
            ("ok", false.into()),
            ("error", "It is in use.".into()),
        ])
    };
    let says = |ws: &Workspace, slot: &str| {
        format!("{:?}", ws.slot(slot).unwrap().view()).contains("It is in use.")
    };
    let shelf = "shell/apps-page#apps/saved-uis#saved";
    // Still there: among the saved UIs, and only once.
    let (_dir, mut ws) = opened();
    ws.send(SHELL, SHELL, "show-saved".into());
    ws.send(SHELL, SHELL, failed());
    fine(&ws);
    assert!(says(&ws, shelf) && !says(&ws, SHELL));
    // Back on all the apps, in another place of the page, or out of it.
    for (to, msg) in [
        (shelf, Data::from("back")),
        (PAGE, map([("go", "improve".into())])),
        (SHELL, "new".into()),
    ] {
        let (_dir, mut ws) = opened();
        ws.send(SHELL, SHELL, "show-saved".into());
        ws.send(to, to, msg);
        assert!(ws.slot(shelf).is_none());
        ws.send(SHELL, SHELL, failed());
        fine(&ws);
        assert!(says(&ws, SHELL), "{to}");
    }
}

/// Each card has a picture: drawing all of them with each letter typed once ran
/// the page out of memory.
#[test]
fn many_saved_uis_are_a_few_cards_at_a_time_and_all_in_reach() {
    const MANY: usize = 60;
    let (_dir, mut ws) = opened();
    let saved = (1..=MANY).map(|number| {
        map([
            ("id", format!("saved-{number}").as_str().into()),
            ("name", format!("Trip {number}.").as_str().into()),
        ])
    });
    let saved = Data::List(saved.collect());
    ws.set_host("chat", map([("available", true.into()), ("saved", saved)]));
    let cards = |ws: &Workspace, slot: &str| -> Vec<usize> {
        let view = format!("{:?}", ws.slot(slot).unwrap().view());
        (1..=MANY)
            .filter(|number| view.contains(&format!("Trip {number}.")))
            .collect()
    };
    ws.send(SHELL, SHELL, "apps".into());
    let query = map([("msg", "query".into()), ("value", "trip".into())]);
    ws.send(PAGE, PAGE, query);
    fine(&ws);
    let found = cards(&ws, PAGE).len();
    assert!((1..MANY / 2).contains(&found), "{found}");
    let view = format!("{:?}", ws.slot(PAGE).unwrap().view());
    assert!(view.contains(&format!("and {} more", MANY - found)));

    ws.send(PAGE, PAGE, map([("go", "improve".into())]));
    let mut reached = Vec::new();
    for _ in 0..MANY {
        let line = cards(&ws, IMPROVE);
        assert!((1..MANY / 2).contains(&line.len()), "{line:?}");
        reached.extend(line);
        ws.send(IMPROVE, IMPROVE, map([("turn", Data::Integer(1))]));
        fine(&ws);
        // Its card may be on another line: what is changed is named still.
        let view = format!("{:?}", ws.slot(IMPROVE).unwrap().view());
        assert!(view.contains("Changing “"), "{view}");
    }
    reached.sort_unstable();
    reached.dedup();
    assert_eq!(reached.len(), MANY);
}

#[test]
fn examples_to_try_scales_with_window_size_and_expands_inline() {
    const TOTAL: usize = 15;
    let (_dir, mut ws) = opened();
    let list = (1..=TOTAL)
        .map(|n| {
            map([
                ("id", format!("ex-{n}").as_str().into()),
                ("title", format!("Example {n}.").as_str().into()),
            ])
        })
        .collect();
    let Data::Map(mut chat) = service() else {
        panic!("a map")
    };
    chat.insert("examples".into(), map([("list", Data::List(list))]));
    ws.set_host("chat", Data::Map(chat));
    ws.send(SHELL, SHELL, "apps".into());
    fine(&ws);

    let shown = |ws: &Workspace| -> usize {
        let view = format!("{:?}", ws.slot(PAGE).unwrap().view());
        (1..=TOTAL)
            .filter(|n| view.contains(&format!("Example {n}.")))
            .count()
    };

    // Standard window shows more than 5 (2 rows of 5 = 10) with an inline expand button.
    sized(&mut ws, 1100, 700);
    let medium = shown(&ws);
    assert!(medium > 5 && medium < TOTAL, "medium={medium}");
    assert!(
        format!("{:?}", ws.slot(PAGE).unwrap().view())
            .contains(&format!("Show {} more", TOTAL - medium))
    );

    // A taller window fits more rows automatically.
    sized(&mut ws, 1100, 980);
    assert_eq!(shown(&ws), TOTAL);

    // Narrow windows still show more than 5 examples and fit extra rows when tall.
    sized(&mut ws, 560, 640);
    let narrow_short = shown(&ws);
    assert!(narrow_short > 5);
    sized(&mut ws, 560, 960);
    assert!(shown(&ws) > narrow_short);

    // Expanding inline on a standard window reveals every example.
    sized(&mut ws, 1100, 700);
    ws.send(PAGE, PAGE, "more-examples".into());
    fine(&ws);
    assert_eq!(shown(&ws), TOTAL);
}
