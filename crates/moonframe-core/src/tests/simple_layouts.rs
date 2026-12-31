//! How Simple's open chats show together (`apps/simple/components/simple-layout`,
//! `layout-asks` and `chat-sheets`), with the plugins Stacked and Beside, which
//! say where each goes.
use {
    super::{
        plugin_packages::{Opened, data, simple as open},
        simple_plugins::{simple as bare, simple_kept, sized},
        *,
    },
    crate::SHELL,
    serde_json::{Value, json},
};

fn chat(number: usize) -> Value {
    json!({
        "id": format!("c{number}"), "owner": SHELL, "cwd": format!("/mods/window-{number}"),
        "status": "live",
        "view": { "title": format!("Secret {number}"), "status": "idle", "rows": [] },
    })
}

fn publish(ws: &mut Workspace, layout: Option<&str>) {
    let chats: Vec<Value> = (1..=8).map(chat).collect();
    let service = json!({
        "available": true, "default": "claude", "agents": ["claude"], "cwd": "/mods",
        "chats": chats, "interface": { "layout": layout },
    });
    ws.set_host("chat", data(service));
    fine(ws);
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn send(ws: &mut Workspace, msg: Value) {
    ws.send(SHELL, SHELL, data(msg));
    fine(ws);
}

/// Shows the chat `number`, as a click in a list of chats does.
fn show(ws: &mut Workspace, number: usize) {
    let heard = state(ws, "heard").and_then(|n| n.as_f64()).unwrap_or(0.0);
    let ask = json!({ "n": heard + 1.0, "chat": format!("c{number}"), "window": number });
    send(ws, json!({ "topic": "simple/open", "value": ask }));
}

/// Simple with the plugin `layout` picked, 1200 wide, and the first chats open.
fn with(layout: &str, chats: usize) -> Opened {
    let (dir, mut ws) = open(layout);
    publish(&mut ws, Some(layout));
    sized(&mut ws, 1200, 800);
    for number in 1..=chats {
        show(&mut ws, number);
    }
    sized(&mut ws, 1200, 800);
    (dir, ws)
}

fn state(ws: &Workspace, key: &str) -> Option<Data> {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    state.get(key).cloned()
}

fn view(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(SHELL).unwrap().view())
}

/// The chats whose words show, each a live one, by number.
fn drawn(ws: &Workspace) -> Vec<usize> {
    let shows = |n: &usize| ws.slot(&format!("shell/agent-chat#talk-{n}")).is_some();
    (1..=9).filter(shows).collect()
}

/// The chats with a sheet or a strip.
fn sheets(ws: &Workspace) -> Vec<usize> {
    let view = view(ws);
    let there = |n: &usize| view.contains(&format!("\"sheet-{n}\""));
    (1..=9).filter(there).collect()
}

/// The layout agents are told shows, and the user's.
fn told(ws: &Workspace) -> (String, String) {
    let look = ws.agent_offers().remove(0).tells.unwrap();
    let layout = look.get("layout").expect("the layout");
    let named = |key| layout.get(key).and_then(Data::as_str).unwrap().to_owned();
    (named("shown"), named("usual"))
}

/// The window of the chat `number`, whose agent asks for `layout`.
fn asks_for(dir: &tempfile::TempDir, ws: &mut Workspace, number: usize, layout: &str) {
    let source = format!(
        "return mod {{ tab = {{ title = 'Desk', props = {{ layout = '{layout}', window = false }} }},
            view = function() return ui.row {{}} end }}"
    );
    let file = format!("mods/window-{number}/main.luau");
    write(&dir.path().join("user"), &file, &source);
    ws.reload();
    sized(ws, 1200, 800);
}

#[test]
fn one_chat_shows_until_a_layout_is_picked() {
    let (_dir, mut ws) = with("beside", 2);
    assert_eq!(drawn(&ws), [1, 2]);
    publish(&mut ws, None);
    assert_eq!((drawn(&ws), sheets(&ws)), (vec![2], vec![]));
    // Nor with one that is gone.
    publish(&mut ws, Some("gone"));
    assert_eq!((drawn(&ws), sheets(&ws)), (vec![2], vec![]));
}

#[test]
fn stacked_shows_the_current_the_one_before_and_strips() {
    let (_dir, mut ws) = with("stacked", 4);
    assert_eq!((drawn(&ws), sheets(&ws)), (vec![3, 4], vec![1, 2, 3, 4]));
    // The first has none before it: the next one shows.
    send(&mut ws, json!({ "sheet": 1 }));
    assert_eq!((drawn(&ws), sheets(&ws)), (vec![1, 2], vec![1, 2, 3, 4]));
    // With no room for another, the current one and the strips.
    sized(&mut ws, 700, 700);
    assert_eq!((drawn(&ws), sheets(&ws)), (vec![1], vec![1, 2, 3, 4]));
}

#[test]
fn beside_shows_as_many_as_fit_and_always_the_current_one() {
    let (_dir, mut ws) = with("beside", 4);
    assert_eq!(drawn(&ws), [2, 3, 4]);
    send(&mut ws, json!({ "sheet": 1 }));
    assert_eq!(drawn(&ws), [1, 2, 3]);
    sized(&mut ws, 600, 700);
    assert_eq!(drawn(&ws), [1]);
}

/// The one that shows no more is still a chat of the list.
/// What is under the pointer stays there until the press on it ends.
#[test]
fn a_press_in_another_chat_makes_it_the_current_one_as_it_ends() {
    let (_dir, mut ws) = with("stacked", 3);
    for phase in ["down", "move"] {
        send(&mut ws, json!({ "sheet": 1, "phase": phase }));
        assert_eq!(drawn(&ws), [2, 3], "{phase}");
    }
    send(&mut ws, json!({ "sheet": 1, "phase": "up" }));
    assert_eq!(drawn(&ws), [1, 2]);
}

#[test]
fn a_tab_closes_and_the_one_beside_it_takes_its_place() {
    let (_dir, mut ws) = with("beside", 3);
    send(&mut ws, json!({ "shut": "3" }));
    assert_eq!(drawn(&ws), [1, 2]);
    assert_eq!(state(&ws, "current"), Some(Data::Integer(2)));
    let Some(Data::List(chats)) = state(&ws, "chats") else {
        panic!("no chats");
    };
    assert!(
        chats
            .iter()
            .any(|chat| chat.get("chat") == Some(&"c3".into()))
    );
}

#[test]
fn the_oldest_goes_once_too_many_are_open() {
    let (_dir, ws) = with("stacked", 7);
    assert_eq!(sheets(&ws), [2, 3, 4, 5, 6, 7]);
}

#[test]
fn a_chat_s_own_holds_while_it_is_current_and_by_hand_comes_first() {
    let (dir, mut ws) = open("stacked");
    publish(&mut ws, None);
    sized(&mut ws, 1200, 800);
    show(&mut ws, 1);
    show(&mut ws, 2);
    asks_for(&dir, &mut ws, 2, "stacked");
    let shown = |ws: &Workspace| told(ws).0;
    assert_eq!((shown(&ws).as_str(), drawn(&ws)), ("stacked", vec![1, 2]));
    // Picked from the list, another is back to the user's.
    show(&mut ws, 1);
    assert_eq!((shown(&ws).as_str(), drawn(&ws)), ("single", vec![1]));
    // Clicked in the layout, it stays in it.
    show(&mut ws, 2);
    send(&mut ws, json!({ "sheet": 1 }));
    assert_eq!((shown(&ws).as_str(), drawn(&ws)), ("stacked", vec![1, 2]));
    show(&mut ws, 2);
    send(&mut ws, json!({ "pick_layout": "single" }));
    assert_eq!((shown(&ws).as_str(), drawn(&ws)), ("single", vec![2]));
}

/// Words not sent yet stay as another layout hides their chat.
#[test]
fn a_draft_is_there_again_once_its_chat_shows() {
    let (dir, mut ws) = simple_kept(&[], &[], Some(Box::new(Memory::default())));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = root.join("examples/plugins/beside/mods/beside/main.luau");
    let source = fs::read_to_string(source).unwrap();
    write(&dir.path().join("user"), "mods/beside/main.luau", &source);
    ws.reload();
    publish(&mut ws, Some("beside"));
    sized(&mut ws, 1200, 800);
    show(&mut ws, 1);
    show(&mut ws, 2);
    let first = "shell/agent-chat#talk-1";
    ws.send(
        first,
        first,
        data(json!({ "msg": "draft", "value": "half a thought" })),
    );
    send(&mut ws, json!({ "pick_layout": "single" }));
    assert_eq!(drawn(&ws), [2]);
    send(&mut ws, json!({ "pick_layout": "beside" }));
    assert_eq!(drawn(&ws), [1, 2]);
    let state = ws.slot(first).unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("draft"), Some(&"half a thought".into()));
}

/// The plugin places numbers: no name, and nothing said, reaches it.
#[test]
fn a_layout_is_told_numbers_alone() {
    let (_dir, ws) = with("stacked", 3);
    let asked = state(&ws, "layout").and_then(|layout| layout.get("ask").cloned());
    let asked = format!("{asked:?}");
    assert!(asked.contains("chats"), "{asked}");
    for word in ["Secret", "c1", "window-"] {
        assert!(!asked.contains(word), "{word}: {asked}");
    }
}

#[test]
fn an_answer_that_leaves_no_room_for_the_current_chat_shows_it_alone() {
    let (_dir, mut ws) = with("stacked", 3);
    for columns in [
        json!([{ "chats": [3], "width": 100 }]),
        json!([{ "chats": [1], "width": 900 }]),
        json!([{ "chats": [3], "width": "wide" }, 7]),
        json!("none"),
        json!([{ "chats": [3], "width": 38, "strip": 38 }]),
        // Enough for the current one, but for what the other takes.
        json!([{ "chats": [1], "width": 1000 }, { "chats": [3], "width": 400 }]),
        json!([{ "chats": [1], "width": 890 }, { "chats": [3], "width": 330, "strip": 50 }]),
    ] {
        let answer = json!({ "layout": "stacked", "columns": columns });
        send(
            &mut ws,
            json!({ "topic": "simple/arranged", "value": answer }),
        );
        assert_eq!((drawn(&ws), sheets(&ws)), (vec![3], vec![]), "{columns}");
    }
    // One that names chats twice, or that are not there, shows each once.
    let columns = json!([
        { "chats": [2, 2, 40], "width": 400 }, { "chats": [3, 2], "width": 700 },
    ]);
    let answer = json!({ "layout": "stacked", "columns": columns });
    send(
        &mut ws,
        json!({ "topic": "simple/arranged", "value": answer }),
    );
    assert_eq!((drawn(&ws), sheets(&ws)), (vec![2, 3], vec![2, 3]));
    // Another layout's is no answer.
    let answer = json!({ "layout": "beside", "columns": [] });
    send(
        &mut ws,
        json!({ "topic": "simple/arranged", "value": answer }),
    );
    assert_eq!(drawn(&ws), [2, 3]);
}

/// The strips alone may leave the current chat too little.
#[test]
fn a_window_too_narrow_for_the_strips_shows_the_current_chat_alone() {
    let (_dir, mut ws) = with("stacked", 6);
    assert_eq!(sheets(&ws), [1, 2, 3, 4, 5, 6]);
    sized(&mut ws, 500, 700);
    assert_eq!((drawn(&ws), sheets(&ws)), (vec![6], vec![]));
    sized(&mut ws, 1200, 800);
    assert_eq!(drawn(&ws), [5, 6]);
}

/// A plugin's own answer for the layout Stacked.
fn answer(ws: &mut Workspace, columns: Value) {
    let answer = json!({ "layout": "stacked", "columns": columns });
    send(ws, json!({ "topic": "simple/arranged", "value": answer }));
}

/// The provider shares no more than four whole.
#[test]
fn at_most_four_show_whole_those_in_one_column_too() {
    let (_dir, mut ws) = with("stacked", 6);
    answer(
        &mut ws,
        json!([{ "chats": [1, 2, 3, 4, 5, 6], "width": 900 }]),
    );
    assert_eq!(drawn(&ws), [1, 2, 3, 6]);
    let columns = json!([
        { "chats": [1, 2], "width": 400 }, { "chats": [3, 4, 5, 6], "width": 700 },
    ]);
    answer(&mut ws, columns);
    assert_eq!(drawn(&ws), [1, 2, 3, 6]);
}

/// What an agent asks is never wider than what shows of it.
/// The cards of a new chat fit its own place, not that of all there are.
#[test]
fn a_new_chat_beside_others_offers_apps_only_with_room_of_its_own() {
    let (_dir, mut ws) = with("stacked", 2);
    send(&mut ws, "new".into());
    sized(&mut ws, 1200, 800);
    let offers = |ws: &Workspace| {
        ws.slot("shell/agent-chat#talk-3/app-doors#doors-3")
            .is_some()
    };
    assert!(drawn(&ws).len() > 1);
    assert!(!offers(&ws));
    // Beside a narrow one there is room, and not with half the height.
    answer(
        &mut ws,
        json!([{ "chats": [1], "width": 300 }, { "chats": [3], "width": 850 }]),
    );
    assert_eq!(drawn(&ws), [1, 3]);
    assert!(offers(&ws));
    answer(&mut ws, json!([{ "chats": [2, 3], "width": 1150 }]));
    assert_eq!(drawn(&ws), [2, 3]);
    assert!(!offers(&ws));
    publish(&mut ws, None);
    assert_eq!(drawn(&ws), [3]);
    assert!(offers(&ws));
}

#[test]
fn the_current_chat_and_one_that_asks_are_laid_out_as_wide_as_they_show() {
    let (_dir, mut ws) = with("stacked", 2);
    let columns = json!([
        { "chats": [1], "width": 400, "full": 7777 }, { "chats": [2], "width": 700, "full": 8888 },
    ]);
    answer(&mut ws, columns);
    assert_eq!(drawn(&ws), [1, 2]);
    let laid_out = |ws: &Workspace, width| view(ws).contains(&format!("width: Some({width}.0)"));
    assert!(laid_out(&ws, 7777) && !laid_out(&ws, 8888));
    let mut chats: Vec<Value> = (1..=8).map(chat).collect();
    chats[0]["waiting"] = json!(true);
    let service = json!({
        "available": true, "default": "claude", "agents": ["claude"], "cwd": "/mods",
        "chats": chats, "interface": { "layout": "stacked" },
    });
    ws.set_host("chat", data(service));
    fine(&ws);
    assert_eq!(drawn(&ws), [1, 2]);
    assert!(!laid_out(&ws, 7777) && laid_out(&ws, 400));
}

/// Two chats in Beside, a mod of the user's here, with something in `regions`.
fn beside_in(regions: &[&str], width: u32) -> Opened {
    let (dir, mut ws) = bare(regions);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = root.join("examples/plugins/beside/mods/beside/main.luau");
    let source = fs::read_to_string(source).unwrap();
    write(&dir.path().join("user"), "mods/beside/main.luau", &source);
    ws.reload();
    publish(&mut ws, Some("beside"));
    sized(&mut ws, width, 800);
    show(&mut ws, 1);
    show(&mut ws, 2);
    (dir, ws)
}

/// The panel and the sidebar take what the user dragged them to.
#[test]
fn the_chats_fill_what_a_wider_panel_and_sidebar_leave() {
    let (_dir, mut ws) = beside_in(&["sidebar", "right"], 1900);
    let across = |ws: &Workspace| {
        let layout = state(ws, "layout").unwrap();
        let arranged = layout.get("arranged").unwrap();
        let Some(Data::List(columns)) = arranged.get("columns") else {
            panic!("no columns");
        };
        let widths = columns.iter().map(|column| column.get("width").unwrap());
        widths.filter_map(Data::as_f64).sum::<f64>()
    };
    let before = across(&ws);
    assert_eq!(drawn(&ws), [1, 2]);
    send(&mut ws, json!({ "msg": "resized", "sizes": [900, 640] }));
    assert_eq!(across(&ws), before - 320.0);
    let sizes = json!([360, 1540]);
    send(&mut ws, json!({ "msg": "sidebar_resized", "sizes": sizes }));
    assert_eq!(across(&ws), before - 440.0);
    assert!(view(&ws).contains("size: Some(360.0)"));
}

/// What the chat provider was last told the user sees beside the current chat.
fn beside(ws: &mut Workspace) -> Option<Data> {
    let sent = ws.take_outbox().into_iter().rev();
    let mut seen = sent.filter(|(_, _, msg)| msg.get("viewing").is_some());
    let (_, _, msg) = seen.next().expect("what the user sees");
    msg.get("beside").cloned()
}

#[test]
fn chats_no_longer_beside_the_current_one_are_no_longer_seen() {
    let one = Some(Data::List(vec!["c1".into()]));
    // With no room for them.
    let (_dir, mut ws) = with("beside", 2);
    assert_eq!(beside(&mut ws), one);
    sized(&mut ws, 600, 700);
    assert_eq!(beside(&mut ws), None);
    // Also when the plugin says no more.
    let (dir, mut ws) = with("beside", 2);
    let quiet = "return mod { region = 'layout', view = function() return ui.row {} end }";
    write(&dir.path().join("user"), "mods/beside/main.luau", quiet);
    ws.reload();
    assert_eq!(beside(&mut ws), one);
    sized(&mut ws, 600, 700);
    assert_eq!((drawn(&ws), beside(&mut ws)), (vec![2], None));
    // And with the last layout plugin gone.
    let (dir, mut ws) = beside_in(&[], 1200);
    assert_eq!(beside(&mut ws), one);
    fs::remove_dir_all(dir.path().join("user/mods/beside")).unwrap();
    ws.reload();
    sized(&mut ws, 1200, 801);
    assert_eq!(drawn(&ws), [2]);
    assert_eq!(beside(&mut ws), None);
}

#[test]
fn those_beside_the_current_one_are_seen_too() {
    let (_dir, mut ws) = with("beside", 1);
    ws.take_outbox();
    show(&mut ws, 2);
    sized(&mut ws, 1200, 801);
    let last = ws.take_outbox().into_iter().rev();
    let seen = last.filter_map(|(_, _, msg)| msg.get("viewing").is_some().then_some(msg));
    let seen = seen.into_iter().next().expect("what the user sees");
    assert_eq!(seen.get("viewing"), Some(&"c2".into()));
    assert_eq!(seen.get("beside"), Some(&Data::List(vec!["c1".into()])));
}

#[test]
fn those_beside_a_new_chat_are_seen_until_something_else_shows() {
    let (_dir, mut ws) = with("beside", 1);
    ws.take_outbox();
    send(&mut ws, json!("new"));
    sized(&mut ws, 1200, 801);
    assert_eq!(drawn(&ws).first(), Some(&1));
    assert_eq!(beside(&mut ws), Some(Data::List(vec!["c1".into()])));
    send(&mut ws, json!("home"));
    assert_eq!(beside(&mut ws), None);
}

/// The app draws the card: Simple only gives it a place, in the chat whose
/// agent asks and in no other.
#[test]
fn a_question_goes_in_the_chat_whose_agent_asks() {
    let (_dir, mut ws) = with("stacked", 2);
    let places = |ws: &Workspace| -> Vec<usize> {
        let place = |n: &usize| {
            let place = format!("shell/agent-chat#talk-{n}/app-question#question-{n}");
            let place = ws.slot(&place);
            place.is_some_and(|place| format!("{:?}", place.view()).contains("app-question"))
        };
        (1..=9).filter(place).collect()
    };
    assert!(places(&ws).is_empty());
    let ask = |window: &str| data(json!({ "window": window, "height": 150 }));
    ws.set_host("question", ask("window-2"));
    fine(&ws);
    assert_eq!(places(&ws), [2]);
    ws.set_host("question", ask("window-8"));
    assert!(places(&ws).is_empty(), "that chat is not open");
    ws.set_host("question", Data::Nil);
    fine(&ws);
}

#[test]
fn an_agent_makes_one_the_user_s() {
    let (_dir, mut ws) = with("stacked", 1);
    // The user can pick another again: nothing asks.
    let question = ws.agent_question(SHELL, "set_layout", Some("single"));
    assert_eq!(question, None);
    let (to, msg) = ws
        .agent_command(SHELL, "set_layout", Some("single"), false)
        .unwrap();
    ws.take_outbox();
    ws.send(&to, &to, msg);
    let sent = format!("{:?}", ws.take_outbox());
    assert!(
        sent.contains("interface") && sent.contains("layout"),
        "{sent}"
    );
}

/// A chat's agent writes its window: that is no plugin the user turned on.
#[test]
fn a_chat_s_window_is_no_layout() {
    let (dir, mut ws) = bare(&[]);
    let source = "return mod { region = 'layout', view = function() return ui.row {} end }";
    write(&dir.path().join("user"), "mods/window-1/main.luau", source);
    ws.reload();
    publish(&mut ws, Some("window-1"));
    assert_eq!(told(&ws), ("single".into(), "single".into()));
}

#[test]
fn settings_offers_what_there_is() {
    let (_dir, mut ws) = with("stacked", 1);
    let page = format!("{:?}", ws.slot("settings-interface").unwrap().view());
    for title in ["One Chat", "Stacked"] {
        assert!(page.contains(title), "{title}: {page}");
    }
    ws.take_outbox();
    let pick = data(json!({ "layout": "single" }));
    ws.send("settings-interface", "settings-interface", pick);
    assert!(format!("{:?}", ws.take_outbox()).contains("interface"));
}

/// Theirs may change while a chat clicked in it, or a new one, shows.
#[test]
fn the_user_s_own_layout_changes_where_it_shows() {
    for msg in [json!({ "sheet": 1 }), json!("new")] {
        let (_dir, mut ws) = with("stacked", 3);
        send(&mut ws, msg);
        assert_eq!(told(&ws).0, "stacked");
        publish(&mut ws, Some("single"));
        assert_eq!(told(&ws), ("single".into(), "single".into()));
        assert!(sheets(&ws).is_empty());
    }
}

/// Simple shows four whole: those opened last, all as wide.
#[test]
fn beside_keeps_to_four_in_a_wide_window() {
    let (_dir, mut ws) = with("beside", 6);
    for width in [1900, 2300, 2560] {
        sized(&mut ws, width, 900);
        assert_eq!(drawn(&ws), [3, 4, 5, 6], "{width}");
        let layout = state(&ws, "layout").unwrap();
        let Some(Data::List(columns)) = layout.get("arranged").and_then(|a| a.get("columns"))
        else {
            panic!("no columns");
        };
        let wide = |column: &Data| column.get("width").and_then(Data::as_f64).unwrap();
        let widths: Vec<f64> = columns.iter().map(wide).collect();
        assert!(
            widths.iter().all(|w| (w - widths[0]).abs() < 4.0),
            "{widths:?}"
        );
    }
}

/// The provider takes the last one in focus for the one the user is in.
#[test]
fn those_beside_the_current_one_do_not_take_its_focus() {
    let (_dir, mut ws) = with("beside", 5);
    ws.take_outbox();
    send(&mut ws, json!({ "sheet": 1 }));
    let sent = ws.take_outbox().into_iter().map(|(_, _, msg)| msg);
    let focus: Vec<Data> = sent.filter(|msg| msg.get("focus").is_some()).collect();
    assert!(
        focus
            .iter()
            .any(|msg| msg.get("focus") == Some(&"c2".into()))
    );
    for msg in focus {
        let current = msg.get("focus") == Some(&"c1".into());
        assert_eq!(msg.get("beside").is_none(), current, "{msg:?}");
    }
}

/// So none of them is deleted for being old.
#[test]
fn those_beside_the_current_one_stay_open_behind_another_window() {
    let (_dir, mut ws) = with("beside", 2);
    ws.take_outbox();
    ws.set_window(crate::WindowState {
        size: Some((1200, 800)),
        active: false,
        ..Default::default()
    });
    fine(&ws);
    let sent = ws.take_outbox().into_iter().rev().map(|(_, _, msg)| msg);
    let mut told = sent.filter(|msg| msg.get("viewing").is_some());
    let told = told.next().expect("what the user sees");
    assert_eq!(told.get("viewing"), Some(&Data::Bool(false)));
    assert_eq!(told.get("beside"), None);
    let open = Data::List(vec!["c2".into(), "c1".into()]);
    assert_eq!(told.get("open"), Some(&open));
}

#[test]
fn a_resize_leaves_what_went_wrong_to_read() {
    let (_dir, mut ws) = with("beside", 2);
    let failed = json!({ "reply": "agent-add", "ok": false, "error": "No such server." });
    send(&mut ws, failed);
    let refused = state(&ws, "refused");
    assert!(refused.is_some());
    sized(&mut ws, 1300, 800);
    assert_eq!(state(&ws, "refused"), refused);
}

/// Nor are those with a strip or a tab alone, also while a list shows.
#[test]
fn chats_open_without_showing_whole_are_told_as_tabs() {
    let tabs = |ws: &mut Workspace| {
        let sent = ws.take_outbox().into_iter().rev().map(|(_, _, msg)| msg);
        let mut told = sent.filter(|msg| msg.get("viewing").is_some());
        told.next().expect("what is open").get("tabs").cloned()
    };
    let ids = |numbers: &[usize]| {
        let ids = numbers.iter().map(|n| format!("c{n}").as_str().into());
        Some(Data::List(ids.collect()))
    };
    let sorted = |tabs: Option<Data>| {
        let Some(Data::List(mut tabs)) = tabs else {
            return tabs;
        };
        tabs.sort_by_key(|id| id.as_str().map(str::to_owned));
        Some(Data::List(tabs))
    };
    let (_dir, mut ws) = with("stacked", 4);
    assert_eq!(drawn(&ws), [3, 4]);
    assert_eq!(sorted(tabs(&mut ws)), ids(&[1, 2]));
    send(&mut ws, json!("history"));
    assert_eq!(sorted(tabs(&mut ws)), ids(&[1, 2, 3]));
    send(&mut ws, json!("history"));
    send(&mut ws, json!({ "shut": "1" }));
    assert_eq!(sorted(tabs(&mut ws)), ids(&[2]));
    // With one chat at a time there are no tabs.
    send(&mut ws, json!({ "pick_layout": "single" }));
    assert_eq!(tabs(&mut ws), None);
}

/// A layout picked for one chat alone is not Home's, which has no chat.
#[test]
fn tabs_of_a_layout_picked_for_one_chat_stay_open_behind_home() {
    let (_dir, mut ws) = with("stacked", 0);
    publish(&mut ws, None);
    for number in 1..=4 {
        show(&mut ws, number);
    }
    send(&mut ws, json!({ "pick_layout": "stacked" }));
    assert_eq!(drawn(&ws), [3, 4]);
    ws.take_outbox();
    send(&mut ws, json!("home"));
    assert_eq!(told(&ws).0, "single");
    sized(&mut ws, 1200, 801);
    let sent = ws.take_outbox().into_iter().rev().map(|(_, _, msg)| msg);
    let mut said = sent.filter(|msg| msg.get("viewing").is_some());
    let Some(Data::List(tabs)) = said.next().and_then(|msg| msg.get("tabs").cloned()) else {
        panic!("no tabs");
    };
    for id in ["c1", "c2", "c3", "c4"] {
        assert!(tabs.contains(&id.into()), "{id}: {tabs:?}");
    }
}
