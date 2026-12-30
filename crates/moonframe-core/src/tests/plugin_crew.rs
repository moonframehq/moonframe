//! Crew (`examples/plugins/crew`) in Simple: a chat its agent proposes joins
//! only from the card's button, Home shows a face for each, and both take no
//! more than the permissions the plugin asks for.

use {
    super::{
        plugin_packages::{data, host, sent, state, words},
        simple_plugins::sized,
        *,
    },
    crate::{Action, AppLayer, Grants, Roots, SHELL},
    serde_json::{Value, json},
};

const CREW: &str = "crew";
const CARD: &str = "crew-card";

fn garden() -> Value {
    json!({
        "name": "Garden", "about": "Tells you when to water.", "color": "teal",
        "round": [[22, 3, 4, 12, 2], [11, 1, 13, 8, 4]],
        "pixel": [
            "..dd....dd..", "..ddd..ddd..", "....dddd....", ".....dd.....",
            "############", "############", ".##e####e##.", ".##e####e##.",
            ".##########.", "..########..", "..########..", "............",
        ],
        "line": [[9, 22, 39, 22, 35, 44, 13, 44, 9, 22], [24, 22, 24, 10.5]],
        "eyes": [18, 30, 28],
    })
}

fn launch(memory: &Memory) -> (tempfile::TempDir, Workspace) {
    beside(memory, "")
}

/// The same, with the user's own mod `rival` when it has a `body`.
fn beside(memory: &Memory, body: &str) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    if !body.is_empty() {
        write(user.path(), "mods/rival/main.luau", body);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plugin = root.join("examples/plugins/crew");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let grants = Grants {
        start_chats: true,
        keep_chats: true,
        pages: false,
        ..Grants::default()
    };
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects"), plugin.clone()],
        Some(app),
        None,
        user.path().to_owned(),
    )
    .granting(&plugin, grants);
    // As a window opens it: without the previews of components, which would
    // share one cascade of messages with Crew at launch.
    let persist = Some(Box::new(memory.clone()) as _);
    let mut ws = Workspace::open_for_window(roots, false, persist, Default::default());
    chats(&mut ws, json!({ "status": "idle" }), false);
    ws.take_outbox();
    (user, ws)
}

/// The chat `a` of the window 1, as the provider shares it.
fn chats(ws: &mut Workspace, view: Value, waiting: bool) {
    let chat = json!({
        "id": "a", "owner": SHELL, "cwd": "/mods/window-1", "status": "live",
        "waiting": waiting, "view": view,
    });
    host(ws, "chat", json!({ "available": true, "chats": [chat] }));
}

/// An agent runs `command`; false when the user has to say yes first.
fn run(ws: &mut Workspace, command: &str, value: Option<&str>) -> bool {
    let Ok((to, msg)) = ws.agent_command(CREW, command, value, false) else {
        return false;
    };
    ws.send(&to, &to, msg);
    fine(ws);
    true
}

fn propose(ws: &mut Workspace, draft: &Value) {
    assert!(run(ws, "propose_crew", Some(&format!("1:a {draft}"))));
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// What an agent is told of the crew.
fn told(ws: &Workspace) -> Data {
    let offers = ws.agent_offers();
    let offer = offers.into_iter().find(|offer| offer.name == CREW);
    offer.unwrap().tells.unwrap()
}

fn list(value: &Data, key: &str) -> usize {
    match value.get(key) {
        Some(Data::List(list)) => list.len(),
        // An empty Luau table.
        _ => 0,
    }
}

fn presses(node: &Node, label: &str, into: &mut Vec<Action>) {
    match node {
        Node::Button(button) if button.label == label => into.extend(button.action.clone()),
        Node::Stack(stack) => {
            for child in &stack.children {
                presses(child, label, into);
            }
        },
        _ => {},
    }
}

/// Presses the button `label` of the card.
fn press(ws: &mut Workspace, label: &str) {
    let mut found = Vec::new();
    presses(ws.slot(CARD).unwrap().view().unwrap(), label, &mut found);
    assert_eq!(found.len(), 1, "{label}");
    ws.dispatch(CARD, &found[0]);
    fine(ws);
}

fn show(ws: &mut Workspace) {
    let open = json!({ "open": { "chat": "a", "window": 1 } });
    ws.send(SHELL, SHELL, data(open));
    fine(ws);
}

/// What the provider was told of the chats kept.
fn kept(ws: &mut Workspace) -> Vec<Data> {
    let sent = sent(ws, "chat").into_iter();
    sent.filter(|msg| msg.get("keep_chat").is_some()).collect()
}

fn keep(on: bool) -> Data {
    data(json!({ "keep_chat": "a", "on": on, "by": CREW }))
}

/// Has the chat `a` in the crew.
fn joined(memory: &Memory) -> (tempfile::TempDir, Workspace) {
    let (user, mut ws) = launch(memory);
    propose(&mut ws, &garden());
    show(&mut ws);
    press(&mut ws, "Add Garden");
    (user, ws)
}

#[test]
fn a_proposal_shows_in_its_chat_and_only_the_user_adds_it() {
    let (_user, mut ws) = launch(&Memory::default());
    propose(&mut ws, &garden());
    assert!(!words(&ws, CARD).contains("Garden"), "no chat shows");
    show(&mut ws);
    assert!(ws.shown().contains(CARD), "it is over the box");
    // The first one: the user picks how all are drawn.
    let card = words(&ws, CARD);
    for said in ["Add Garden to your crew?", "Line", "Round", "Pixel"] {
        assert!(card.contains(said), "{said}: {card}");
    }
    assert_eq!(list(&told(&ws), "members"), 0);
    assert!(kept(&mut ws).is_empty());

    ws.send(CARD, CARD, data(json!({ "look": "pixel" })));
    press(&mut ws, "Add Garden");
    let told_now = told(&ws);
    assert_eq!(list(&told_now, "members"), 1);
    assert_eq!(told_now.get("look"), Some(&"pixel".into()));
    assert_eq!(kept(&mut ws), [keep(true)]);
    assert!(!words(&ws, CARD).contains("Garden"));

    // Proposed again, it is changed, in the look picked.
    let mut again = garden();
    again["name"] = "Plants".into();
    propose(&mut ws, &again);
    let card = words(&ws, CARD);
    assert!(card.contains("Change Plants in your crew?"), "{card}");
    assert!(!card.contains("Pixel"), "{card}");
    press(&mut ws, "Not now");
    assert!(format!("{:?}", told(&ws)).contains("Garden"));
    propose(&mut ws, &again);
    press(&mut ws, "Change");
    assert_eq!(list(&told(&ws), "members"), 1);
    assert!(format!("{:?}", told(&ws)).contains("Plants"));
}

#[test]
fn an_agent_hears_how_to_draw_and_what_to_fix() {
    let (_user, mut ws) = launch(&Memory::default());
    assert_eq!(told(&ws).get("how"), None);
    assert!(run(&mut ws, "how_to_propose", None));
    assert!(format!("{:?}", told(&ws).get("how")).contains("12 rows of 12"));

    let bad = |key: &str, value: Value| {
        let mut draft = garden();
        draft[key] = value;
        draft
    };
    let mut teeth = garden();
    teeth["pixel"][7] = "############".into();
    let many = |one: Value, count: usize| Value::Array(vec![one; count]);
    for (draft, why) in [
        (bad("name", "".into()), "`name`"),
        (bad("name", "Seventeen letters".into()), "`name`"),
        (bad("about", "two\nlines".into()), "`about`"),
        (bad("color", "beige".into()), "`color`"),
        (bad("round", json!([])), "`round`"),
        (bad("round", many(json!([1, 1, 1, 1, 1]), 7)), "`round`"),
        (bad("round", json!([[1, 1, 1, 49, 1]])), "`round`"),
        (bad("pixel", json!(["e"])), "`pixel`"),
        (teeth, "two eyes"),
        (bad("line", json!([[1, 2, 3, 4, 5]])), "`line`"),
        (bad("line", json!([[1, 2, 3, -4]])), "`line`"),
        (bad("line", json!("1 2 3 4")), "`line`"),
        (bad("eyes", json!([18, 26, 28])), "`eyes`"),
        (bad("eyes", json!([18, 30, 40])), "`eyes`"),
        (bad("svg", json!("<svg>")), "no `svg`"),
        (json!([1]), "it has no"),
    ] {
        propose(&mut ws, &draft);
        let told = told(&ws);
        let problem = format!("{:?}", told.get("problem"));
        assert!(problem.contains(why), "{why}: {problem}");
        assert_eq!(list(&told, "proposed"), 0, "{why}");
    }
    for text in ["1:a {\"name\":", "1:a {} more", "a {}", "1:a [[[[[[1]]]]]]"] {
        assert!(run(&mut ws, "propose_crew", Some(text)));
        assert!(told(&ws).get("problem").is_some(), "{text}");
    }
    // Said right, with letters written as JSON may: then none is left.
    let text = garden().to_string().replace("Garden", r"Jard\u00edn");
    assert!(run(&mut ws, "propose_crew", Some(&format!("1:a {text}"))));
    let told = told(&ws);
    assert_eq!((told.get("problem"), told.get("how")), (None, None));
    assert!(format!("{told:?}").contains("Jardín"), "{told:?}");
}

#[test]
fn home_shows_how_each_one_stands_and_takes_one_off() {
    let (_user, mut ws) = joined(&Memory::default());
    ws.send(SHELL, SHELL, "home".into());
    assert!(ws.shown().contains(CREW));
    for (status, waiting, says) in [
        ("idle", false, "Resting"),
        ("working", false, "Working"),
        ("working", true, "Needs a reply"),
    ] {
        chats(&mut ws, json!({ "status": status }), waiting);
        let row = format!("{:?}", ws.slot(CREW).unwrap().view().unwrap());
        assert!(row.contains("Garden") && row.contains(says), "{says}");
    }
    kept(&mut ws);
    ws.send(CREW, CREW, data(json!({ "menu": "a" })));
    ws.send(CREW, CREW, data(json!({ "pick": "leave" })));
    assert_eq!(kept(&mut ws), [keep(false)]);
    assert!(words(&ws, CREW).contains("Give an agent one thing"));
}

/// Turned on, it opens Home and says what to do first there.
#[test]
fn turned_on_it_shows_the_crew() {
    let plugin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/crew");
    let (_user, mut ws) = launch(&Memory::default());
    show(&mut ws);
    assert!(!ws.shown().contains(CREW));
    assert!(ws.plugin_turned_on(&plugin));
    fine(&ws);
    assert!(ws.shown().contains(CREW));
    assert_eq!(state(&ws, CREW, "adding"), Some(true.into()));
    let note = plugin_show::note(&ws);
    assert!(note.starts_with("Opened Home | Crew is on | Your crew lives here."));
    // One with a crew already is not asked to add another.
    // Its folder is known however the path to it is written.
    let (_user, mut ws) = joined(&Memory::default());
    assert!(ws.plugin_turned_on(Path::new("../../examples/plugins/crew")));
    assert_eq!(state(&ws, CREW, "adding"), Some(false.into()));
}

#[test]
fn a_click_on_a_face_opens_its_chat() {
    let (_user, mut ws) = joined(&Memory::default());
    ws.send(SHELL, SHELL, "home".into());
    ws.send(CREW, CREW, data(json!({ "open": "a" })));
    fine(&ws);
    assert!(!ws.shown().contains(CREW), "Home is left");
    let shown = ws.topic("simple/chats").unwrap().get("current").cloned();
    assert_eq!(shown, Some("a".into()));
}

#[test]
fn only_the_user_s_own_words_start_a_chat() {
    let (_user, mut ws) = launch(&Memory::default());
    ws.send(SHELL, SHELL, "home".into());
    ws.send(CREW, CREW, "add".into());
    let field = format!("{CREW}/example-field#add");
    let enter = data(json!({ "msg": "send", "value": "my plants" }));
    // Not a click: the field hears it, and the app refuses.
    ws.send(&field, &field, enter.clone());
    assert!(
        words(&ws, CREW).contains("own click"),
        "{}",
        words(&ws, CREW)
    );
    // Refused, their words are in the field again.
    assert_eq!(state(&ws, &field, "draft"), Some("my plants".into()));
    let send = Action::Send {
        to: None,
        msg: enter,
    };
    ws.take_outbox();
    ws.dispatch_press(&field, &send);
    fine(&ws);
    assert!(!ws.shown().contains(CREW), "the new chat shows");
    let sent = sent(&mut ws, "chat");
    assert!(sent.iter().any(|msg| msg.get("start").is_some()));
    // The words wait in the new chat for its agent.
    let talk = (1..9)
        .find_map(|seat| ws.slot(&format!("{SHELL}/agent-chat#talk-{seat}")))
        .unwrap();
    let waits = format!("{:?}", talk.state());
    assert!(
        waits.contains("my plants: look after this for me"),
        "{waits}"
    );
    assert_eq!(state(&ws, CREW, "adding"), Some(false.into()));
}

#[test]
fn a_member_whose_chat_is_deleted_goes_and_an_agent_has_to_ask() {
    let (_user, mut ws) = joined(&Memory::default());
    assert!(!run(&mut ws, "leave_crew", Some("1:a")));
    let (question, _) = ws.agent_question(CREW, "leave_crew", Some("1:a")).unwrap();
    assert_eq!(question, "Take Garden off your crew?");
    ws.send(SHELL, SHELL, data(json!({ "forget": "a", "window": 1 })));
    fine(&ws);
    assert_eq!(list(&told(&ws), "members"), 0);
}

#[test]
fn crew_handles_the_last_chat_in_a_full_retention_batch() {
    let (_user, mut ws) = joined(&Memory::default());
    kept(&mut ws);
    let mut deleted: Vec<_> = (1..128).map(|n| format!("gone-{n}")).collect();
    deleted.push("a".to_owned());
    ws.send(
        "provider:chat",
        SHELL,
        data(json!({ "deleted_chats": deleted })),
    );
    fine(&ws);
    assert_eq!(list(&told(&ws), "members"), 0);
    assert_eq!(kept(&mut ws), [keep(false)]);
}

#[test]
fn the_crew_is_there_at_the_next_launch_and_kept_again() {
    let memory = Memory::default();
    let (_first, mut ws) = joined(&memory);
    ws.flush();
    drop(ws);
    let user = tempfile::tempdir().unwrap();
    drop(user);
    let (_second, ws) = launch(&memory);
    fine(&ws);
    assert!(format!("{:?}", told(&ws)).contains("Garden"));
}

#[test]
fn its_page_in_settings_picks_the_look() {
    let (_user, mut ws) = joined(&Memory::default());
    let page = "crew-settings";
    assert!(words(&ws, page).contains("Faces"), "{}", words(&ws, page));
    ws.send(page, page, data(json!({ "look": "round" })));
    fine(&ws);
    assert_eq!(told(&ws).get("look"), Some(&"round".into()));
    assert_eq!(state(&ws, page, "look"), Some("round".into()));
}

/// Another mod adds, changes and removes nobody with what Crew was allowed.
#[test]
fn no_other_mod_drives_the_crew() {
    let rival = "return mod {
        init = function() return {} end,
        update = function(state, msg)
            if msg.go then return state, { msg.go } end
        end,
        view = function() return ui.text 'here' end,
    }";
    let (_user, mut ws) = beside(&Memory::default(), rival);
    propose(&mut ws, &garden());
    show(&mut ws);
    press(&mut ws, "Add Garden");
    let mut other = garden();
    other["name"] = "Plants".into();
    propose(&mut ws, &other);
    fine(&ws);
    kept(&mut ws);
    let before = told(&ws);
    let gone = json!({ "topic": "shell/closed-chat", "value": "a" });
    let nobody = json!({ "crew": { "members": [], "proposed": [], "look": "pixel" } });
    for (to, msg) in [
        (CREW, json!({ "join": "a", "look": "pixel" })),
        (CREW, json!({ "refuse": "a" })),
        (CREW, json!({ "msg": "leave", "value": "1:a" })),
        (CREW, json!({ "msg": "look", "value": "pixel" })),
        (
            CREW,
            json!({ "msg": "propose", "value": format!("1:b {}", garden()) }),
        ),
        (CREW, gone),
        (CARD, nobody.clone()),
        ("crew-settings", nobody),
        ("topic:shell/closed-chat", json!("a")),
        ("topic:shell/deleted-chats", json!({ "a": true })),
    ] {
        let go = data(json!({ "go": { "to": to, "msg": msg } }));
        ws.dispatch_press("rival", &Action::Send { to: None, msg: go });
        assert!(ws.slot("rival").unwrap().error().is_some(), "{to} {msg}");
        assert_eq!(told(&ws), before, "{to} {msg}");
        assert!(kept(&mut ws).is_empty(), "{to} {msg}");
    }
    assert!(words(&ws, CARD).contains("Change Plants in your crew?"));
    // Its own card still does.
    ws.send("rival", "rival", data(json!({ "go": null })));
    press(&mut ws, "Change");
    assert!(format!("{:?}", told(&ws)).contains("Plants"));
}

/// Deleted while the plugin was off: the provider says so as it is asked to
/// keep it again.
#[test]
fn a_member_whose_chat_went_while_crew_was_off_goes_too() {
    let (_user, mut ws) = joined(&Memory::default());
    let answer = |gone: bool| json!({ "action": "keep_chat", "reply": "keep_chat", "ok": true, "chat": "a", "gone": gone });
    ws.send("provider:chat", SHELL, data(answer(false)));
    assert_eq!(list(&told(&ws), "members"), 1);
    ws.send("provider:chat", SHELL, data(answer(true)));
    fine(&ws);
    assert_eq!(list(&told(&ws), "members"), 0);
}

/// An app's panel shows its own chat over the one the window has open: the
/// card there is about the panel's.
#[test]
fn in_an_app_s_panel_the_card_is_about_that_chat() {
    let app = "return mod {
        tab = { title = 'Desk', props = { app = true } },
        view = function() return ui.text 'desk' end,
    }";
    let (user, mut ws) = launch(&Memory::default());
    write(user.path(), "mods/window-2/main.luau", app);
    ws.reload();
    sized(&mut ws, 1100, 700);
    let chat = |id: &str, number: u32| {
        json!({
            "id": id, "owner": SHELL, "cwd": format!("/mods/window-{number}"),
            "status": "live", "view": { "status": "idle" },
        })
    };
    let chats = json!({
        "available": true, "chats": [chat("a", 1), chat("b", 2)],
        "bar": { "kept": ["window-2"] },
    });
    host(&mut ws, "chat", chats);
    propose(&mut ws, &garden());
    let mut plants = garden();
    plants["name"] = "Plants".into();
    assert!(run(&mut ws, "propose_crew", Some(&format!("2:b {plants}"))));
    show(&mut ws);
    assert!(words(&ws, CARD).contains("Add Garden to your crew?"));

    ws.send(SHELL, SHELL, data(json!({ "activity": "window-2" })));
    ws.send(SHELL, "app-chat#app-chat", "side".into());
    fine(&ws);
    let card = words(&ws, CARD);
    assert!(card.contains("Add Plants to your crew?"), "{card}");
    ws.send(SHELL, "app-chat#app-chat", "close".into());
    fine(&ws);
    assert!(words(&ws, CARD).contains("Add Garden to your crew?"));
    // The same as the app itself is left.
    ws.send(SHELL, "app-chat#app-chat", "side".into());
    assert!(words(&ws, CARD).contains("Plants"));
    ws.send(SHELL, SHELL, data(json!({ "activity": "window-2" })));
    show(&mut ws);
    assert!(words(&ws, CARD).contains("Garden"));
}
