//! The example chats Simple ships (`apps/simple/examples`): each window
//! runs confined, as the app hosts it, and works when it is used; the cards
//! and the conversation ask the shell for what the user picks.

use {
    crate::{
        AppLayer, Roots, SHELL,
        entries::Entries,
        tests::*,
        view_access::{Acting, ViewAct, ViewTree},
    },
    std::collections::BTreeSet,
};

/// A shell of the test's own: it draws `VIEW` and notes what it hears.
const LISTENS: &str = r#"
local example_chat = use "example-chat"
local example_gallery = use "example-gallery"
return mod {
  init = function() return { heard = {} } end,
  update = function(state, msg) table.insert(state.heard, msg) end,
  view = function(state, app)
    local examples = app.chat and app.chat.examples or { list = {} }
    return VIEW
  end,
}
"#;

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/simple/examples")
}

fn ids() -> Vec<String> {
    let mut ids: Vec<String> = fs::read_dir(folder())
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect();
    ids.sort();
    assert!(!ids.is_empty());
    ids
}

/// The example's window is a mod of the app, which only shows what the
/// providers tell it (`simple_chats_window`), and not one that runs confined.
fn is_apps(id: &str) -> bool {
    !folder().join(id).join("window").is_dir()
}

/// Simple with `view` as its shell, and the windows of `hosted` confined.
fn simple(view: &str, hosted: &[String]) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    write(user.path(), "main.luau", &LISTENS.replace("VIEW", view));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        [
            root.join("examples/projects"),
            root.join("examples/plugins/past-chats"),
            root.join("examples/plugins/trip-map"),
        ],
        Some(app),
        None,
        user.path().to_owned(),
    );
    let entries = Entries::default();
    for id in hosted {
        entries
            .add_received(&format!("example-{id}"), folder().join(id).join("window"))
            .unwrap();
    }
    let mut ws = Workspace::open(entries.apply(roots), false);
    ws.set_host("chat", service(&[]));
    ws.take_requests();
    (user, ws)
}

/// `app.chat` with the examples as the provider shares them, those of `read`
/// opened, and what was said in each.
fn service(read: &[&str]) -> Data {
    let list: Vec<serde_json::Value> = ids()
        .iter()
        .map(|id| {
            let about = fs::read(folder().join(id).join("example.json")).unwrap();
            let about: serde_json::Value = serde_json::from_slice(&about).unwrap();
            let mut example = about.clone();
            example["id"] = id.as_str().into();
            example["following"] = "after".into();
            example["unread"] = (!read.contains(&id.as_str())).into();
            example["messages"] = about["steps"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|step| {
                    [
                        serde_json::json!({ "who": "user", "text": step["ask"] }),
                        serde_json::json!({ "who": "agent", "text": step["answer"] }),
                    ]
                })
                .collect();
            example
        })
        .collect();
    let unread = list.len() - read.len();
    data(&serde_json::json!({
        "available": true, "default": "claude", "cwd": "/mods", "chats": [],
        "examples": { "hidden": false, "unread": unread, "list": list },
    }))
}

fn data(value: &serde_json::Value) -> Data {
    match value {
        serde_json::Value::Null => Data::Nil,
        serde_json::Value::Bool(value) => Data::Bool(*value),
        serde_json::Value::Number(value) => value
            .as_i64()
            .map_or_else(|| Data::Number(value.as_f64().unwrap()), Data::Integer),
        serde_json::Value::String(value) => value.as_str().into(),
        serde_json::Value::Array(values) => Data::List(values.iter().map(data).collect()),
        serde_json::Value::Object(fields) => Data::Map(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), data(value)))
                .collect(),
        ),
    }
}

fn tree(ws: &Workspace, name: &str) -> ViewTree {
    ws.view_tree(name, &|_| true, &|_, _| None).unwrap()
}

/// Clicks `reference` of `name`, whether or not it takes one.
fn click(ws: &mut Workspace, name: &str, reference: &str) -> bool {
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(name, &|_| true, reference, &ViewAct::Click)
    else {
        return false;
    };
    ws.dispatch(&owner, &action);
    true
}

/// Clicks what is called `label`.
fn press(ws: &mut Workspace, name: &str, label: &str) {
    let tree = tree(ws, name);
    let found = tree.nodes.iter().find(|node| node.name.contains(label));
    let found = found.unwrap_or_else(|| panic!("no {label} in {}", tree.lines()));
    let reference = found.reference.clone();
    assert!(click(ws, name, &reference), "{label} takes no click");
}

fn heard(ws: &Workspace) -> Vec<Data> {
    match ws
        .slot(SHELL)
        .unwrap()
        .state()
        .unwrap()
        .unwrap()
        .get("heard")
    {
        Some(Data::List(heard)) => heard.to_vec(),
        _ => Vec::new(),
    }
}

fn state(ws: &Workspace, name: &str) -> String {
    format!("{:?}", ws.slot(name).unwrap().state().unwrap())
}

/// Nothing went wrong, and nothing left the window. What it tried to send
/// out would be its problem, and what it may not draw a mark in its place.
fn sound(ws: &mut Workspace, what: &str) {
    assert!(ws.problems().is_empty(), "{what}: {:?}", ws.problems());
    assert!(ws.take_outbox().is_empty(), "{what}");
    assert!(ws.take_requests().is_empty(), "{what}");
}

#[test]
fn every_control_of_every_window_works_confined() {
    for id in ids().into_iter().filter(|id| !is_apps(id)) {
        let name = format!("received:example-{id}");
        let shown = format!("{name}#shown");
        let view = format!(r#"ui.mount {{ "{name}", id = "shown", props = {{ shown = true }} }}"#);
        let (_user, mut ws) = simple(&view, std::slice::from_ref(&id));
        ws.take_outbox();
        ws.take_requests();
        sound(&mut ws, &id);
        // Each control as it is drawn, and those a click brings. One that
        // goes on forever, as the next card does, is used a few times.
        let mut used = BTreeSet::new();
        for _ in 0..80 {
            let next = tree(&ws, &shown)
                .nodes
                .into_iter()
                .map(|node| (node.name, node.reference))
                .find(|control| !used.contains(control));
            let Some(control) = next else {
                break;
            };
            click(&mut ws, &shown, &control.1);
            sound(&mut ws, &format!("{id}: {}", control.0));
            used.insert(control);
        }
        assert!(ws.slot(&shown).unwrap().view().is_some(), "{id}");
    }
}

#[test]
fn saved_hours_reach_the_right_client_in_the_report() {
    let view = r#"ui.mount { "received:example-hours", id = "shown" }"#;
    let (_user, mut ws) = simple(view, &["hours".to_owned()]);
    let shown = "received:example-hours#shown";
    let board = "received:example-hours#shown/data-dashboard#summary";
    ws.take_outbox();
    ws.take_requests();
    press(&mut ws, shown, "Sketches");
    let form = tree(&ws, shown);
    let field = form
        .nodes
        .iter()
        .find(|n| n.role == "textbox" && n.name == "Hours")
        .unwrap_or_else(|| panic!("{}", form.lines()));
    let Ok(Acting::Fill {
        owner,
        change: Some(change),
        text,
        ..
    }) = ws.view_act(
        shown,
        &|_| true,
        &field.reference,
        &ViewAct::Fill("6".into()),
    )
    else {
        panic!("Hours takes no input")
    };
    ws.send(&owner, &owner, crate::Input::message(&change, &text));
    press(&mut ws, shown, "Save");
    press(&mut ws, shown, "Report");
    sound(&mut ws, "hours");
    let report = tree(&ws, board).lines();
    assert!(report.contains("Client · Finch Coffee · 8"), "{report}");
    assert!(
        report.contains("Finch Coffee Packaging Sketches 6"),
        "{report}"
    );
}

#[test]
fn a_window_does_what_its_chat_says() {
    let open = |id: &str| {
        let shown = format!("received:example-{id}#shown");
        let view = format!(r#"ui.mount {{ "received:example-{id}", id = "shown" }}"#);
        let (user, mut ws) = simple(&view, &[id.to_owned()]);
        ws.take_outbox();
        ws.take_requests();
        (user, ws, shown)
    };
    let (_user, mut ws, offers) = open("offers");
    assert!(tree(&ws, &offers).lines().contains("74%"));
    let weigh = |value| Data::map([("weigh", "time".into()), ("value", Data::Integer(value))]);
    ws.send(&offers, &offers, weigh(0));
    assert!(!tree(&ws, &offers).lines().contains("74%"));

    let (_user, mut ws, run) = open("run");
    press(&mut ws, &run, "10");
    assert!(state(&ws, &run).contains("race") || state(&ws, &run).contains("long"));

    // A card moves on a click, or as it is dropped on a column.
    let (_user, mut ws, board) = open("move");
    assert!(tree(&ws, &board).lines().contains("2 of 9 done"));
    assert!(tree(&ws, &board).lines().contains("Drag a card"));
    press(&mut ws, &board, "Sell the old sofa");
    assert!(tree(&ws, &board).lines().contains("3 of 9 done"));
    let carry = Data::map([("card", "van".into())]);
    let drop = Data::map([
        ("into", "done".into()),
        ("phase", "drop".into()),
        ("carry", carry),
    ]);
    ws.send(&board, &board, drop);
    assert!(tree(&ws, &board).lines().contains("4 of 9 done"));

    let (_user, mut ws, verbs) = open("verbs");
    press(&mut ws, &verbs, "tuve");
    assert!(tree(&ws, &verbs).lines().contains("1 right so far"));
    press(&mut ws, &verbs, "Next verb");
    assert!(tree(&ws, &verbs).lines().contains("nosotros"));

    let (_user, mut ws, toast) = open("toast");
    let write = Data::map([("write", true.into()), ("value", "To the soup".into())]);
    ws.send(&toast, &toast, write);
    assert!(tree(&ws, &toast).lines().contains("3 words"));

    // An answer moves what was asked to the answers, until it is taken back.
    let (_user, mut ws, office) = open("office");
    press(&mut ws, &office, "Decide");
    assert!(tree(&ws, &office).lines().contains("2 things to decide"));
    press(&mut ws, &office, "Yes");
    let decided = tree(&ws, &office).lines();
    assert!(decided.contains("1 thing to decide") && decided.contains("no result yet"));
    press(&mut ws, &office, "Take back");
    assert!(tree(&ws, &office).lines().contains("2 things to decide"));
    for (page, shows) in [
        ("Goals", "Slipping"),
        ("Map", "3 things need a look"),
        ("Activity", "Working now"),
    ] {
        press(&mut ws, &office, page);
        assert!(tree(&ws, &office).lines().contains(shows), "{page}");
    }

    // Work goes on to the next station.
    let (_user, mut ws, factory) = open("factory");
    assert!(
        tree(&ws, &factory)
            .lines()
            .contains("3 in the works, 2 shipped today")
    );
    // The first of each: the login fix, and dark mode.
    press(&mut ws, &factory, "Approve");
    press(&mut ws, &factory, "Start");
    let went_on = tree(&ws, &factory).lines();
    assert!(
        went_on.contains("4 in the works, 3 shipped today"),
        "{went_on}"
    );
    assert!(went_on.contains("Live just now") && !went_on.contains("+48 −12, tests pass"));

    // The day plays from landing to landing, until everything is shipped.
    press(&mut ws, &factory, "Play the day");
    let landed = |round| Data::map([("next", Data::Integer(round))]);
    for round in 1..200 {
        ws.send(&factory, &factory, landed(round));
    }
    let shipped = tree(&ws, &factory).lines();
    assert!(
        shipped.contains("0 in the works, 15 shipped today"),
        "{shipped}"
    );
    press(&mut ws, &factory, "Play it again");
    assert!(
        tree(&ws, &factory)
            .lines()
            .contains("3 in the works, 2 shipped today")
    );
    sound(&mut ws, "factory");

    // A screen opens to its whole log; the map steps through what was said.
    let (_user, mut ws, mission) = open("mission");
    assert!(!tree(&ws, &mission).lines().contains("read src/store.rs"));
    let otto = Data::map([("open", "otto".into())]);
    ws.send(&mission, &mission, otto);
    assert!(tree(&ws, &mission).lines().contains("read src/store.rs"));
    press(&mut ws, &mission, "Map");
    assert!(
        tree(&ws, &mission)
            .lines()
            .contains("Tester to Otto: all 38 pass")
    );
    press(&mut ws, &mission, "The next message");
    assert!(
        tree(&ws, &mission)
            .lines()
            .contains("Otto to Lead: sync is ready to review")
    );

    let (_user, mut ws, morning) = open("morning");
    assert!(tree(&ws, &morning).lines().contains("two things need you"));
    press(&mut ws, &morning, "Yes");
    assert!(tree(&ws, &morning).lines().contains("one thing needs you"));
    press(&mut ws, &morning, "Take back");
    assert!(tree(&ws, &morning).lines().contains("two things need you"));

    // The numbers the chat explains are on the map, until a part is picked.
    let (_user, mut ws, stack) = open("stack");
    let measure = |ws: &mut Workspace, tab: &str| {
        let map = format!("{stack}/system-map#map-{tab}");
        let size = Data::map([
            ("measured", true.into()),
            ("width", Data::Integer(820)),
            ("height", Data::Integer(760)),
        ]);
        ws.send(&map, &map, size);
        map
    };
    let map = measure(&mut ws, "stack");
    let numbered = tree(&ws, &map).lines();
    assert!(numbered.contains("1. Message box") && numbered.contains("5. Core"));
    press(&mut ws, &map, "SQLite");
    assert!(!tree(&ws, &map).lines().contains("1. Message box"));
    assert!(tree(&ws, &stack).lines().contains("on your computer"));
    for (tab, part) in [("Modules", "Trip map"), ("Packages", "chat-view")] {
        press(&mut ws, &stack, tab);
        let map = measure(&mut ws, &tab.to_lowercase());
        press(&mut ws, &map, part);
        assert!(tree(&ws, &stack).lines().contains(part), "{tab}");
    }

    // Starring wins whatever matters, and the chat's links post its words.
    let (_user, mut ws, star) = open("star");
    let about = fs::read_to_string(folder().join("star/example.json")).unwrap();
    for tone in ["Modest", "Honest", "Unhinged"] {
        press(&mut ws, &star, tone);
        let shown = tree(&ws, &star);
        let post = shown.nodes.iter().map(|node| node.name.as_str());
        let post = post.chain(shown.lines().lines()).find_map(|line| {
            let from = line.find("I asked").or_else(|| line.find("I told"))?;
            let site = "https://moonframe.dev/simple/";
            let end = line.find(site)? + site.len();
            Some(line[from..end].to_owned())
        });
        let words = post.unwrap_or_else(|| panic!("no {tone} post"));
        // The whole link of that tone, so none can post another's words.
        let encoded: String = words
            .bytes()
            .map(|byte| match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    char::from(byte).to_string()
                },
                _ => format!("%{byte:02X}"),
            })
            .collect();
        let link = format!("[{tone}](https://x.com/intent/post?text={encoded})");
        assert!(about.contains(&link), "{tone}: {link}");
    }
    for _ in 0..4 {
        let again = Data::map([("again", true.into())]);
        ws.send(&star, &star, again);
    }
    assert!(tree(&ws, &star).lines().contains("gone home"));

    // No photos, no lookup and no way to where the user is.
    let (_user, mut ws, trip) = open("trip");
    let shown = tree(&ws, &trip).lines();
    assert!(shown.contains("Highway 1 closes"), "{shown}");
    assert!(
        shown.contains("(a guess)") && !shown.contains("Photo"),
        "{shown}"
    );
    press(&mut ws, &trip, "McWay Falls");
    assert!(
        tree(&ws, &trip)
            .lines()
            .contains("the beach itself is closed")
    );
    sound(&mut ws, "trip");

    // Film review workshop: frame stepping, speed, A/B compare, beats, and comments.
    let (_user, mut ws, film) = open("film");
    assert!(tree(&ws, &film).lines().contains("0:44:07"));
    press(&mut ws, &film, "Next frame");
    assert!(tree(&ws, &film).lines().contains("0:44:08"));
    press(&mut ws, &film, "Previous frame");
    assert!(tree(&ws, &film).lines().contains("0:44:07"));
    press(&mut ws, &film, "Compare");
    assert!(tree(&ws, &film).lines().contains("Cut 04 · Reference"));
    press(&mut ws, &film, "Comments (2 open)");
    press(&mut ws, &film, "Resolve");
    assert!(tree(&ws, &film).lines().contains("Comments (1 open)"));
    sound(&mut ws, "film");
}

#[test]
fn the_gallery_opens_examples_marks_them_read_and_toggles_the_welcome() {
    let (_user, mut ws) = simple("example_gallery { examples = examples.list }", &[]);
    ws.take_outbox();
    let titles = tree(&ws, SHELL).lines();
    assert_eq!(
        titles.matches("not opened yet").count(),
        ids().len(),
        "{titles}"
    );
    press(&mut ws, SHELL, "Compare two job offers");
    press(&mut ws, SHELL, "Mark all as read");
    press(&mut ws, SHELL, "Show in new chats");
    assert_eq!(heard(&ws), [
        Data::map([("example", "offers".into())]),
        "read-examples".into(),
        Data::map([("hide_examples", true.into())]),
    ]);
    // Once all are read there is nothing to mark.
    let all = ids();
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    ws.set_host("chat", service(&all));
    let read = tree(&ws, SHELL).lines();
    assert!(!read.contains("Mark all as read") && !read.contains("not opened yet"));
    sound(&mut ws, "gallery");
}

#[test]
fn an_example_ends_in_a_chat_of_ones_own() {
    let at = ids().iter().position(|id| id == "offers").unwrap() + 1;
    let view =
        format!(r#"example_chat {{ id = "e", example = examples.list[{at}], link = "link" }}"#);
    let (_user, mut ws) = simple(&view, &[]);
    ws.take_outbox();
    let shown = tree(&ws, SHELL).lines();
    assert!(shown.contains("Example · made with 2 messages"), "{shown}");
    press(&mut ws, SHELL, "Compare my offers");
    press(&mut ws, SHELL, "Next example");
    let field = "shell/example-chat#e/example-field#field-offers";
    // Nothing typed, nothing sent.
    ws.send(field, field, "send".into());
    let typed = |msg: &str| Data::map([("msg", msg.into()), ("value", " Two flats ".into())]);
    ws.send(field, field, typed("draft"));
    ws.send(field, field, "send".into());
    ws.send(field, field, typed("send"));
    let heard = heard(&ws);
    let start = |words: &str| Data::map([("start_from", words.into())]);
    assert!(matches!(
        heard[0].get("start_from"),
        Some(Data::String(prompt)) if prompt.contains("job offers")
    ));
    assert_eq!(heard[1..], [
        Data::map([("example", "after".into())]),
        start("Two flats"),
        start("Two flats"),
    ]);
    // Never an agent: the shell alone starts one.
    sound(&mut ws, "example chat");
}

/// The look has no button in the window: the conversation shows how to ask.
#[test]
fn what_may_be_said_next_changes_the_apps_own_window() {
    let at = ids().iter().position(|id| id == "own-chats").unwrap() + 1;
    let view = format!(
        r#"ui.row {{ example_chat {{ id = "e", example = examples.list[{at}], link = "link" }},
            ui.mount {{ "own-chats", id = "shown", props = {{ shown = true }} }} }}"#
    );
    let (_user, mut ws) = simple(&view, &[]);
    let talk = "shell/example-chat#e";
    let look = |ws: &Workspace| state(ws, "own-chats#shown");
    assert!(look(&ws).contains("console"));
    assert!(!tree(&ws, talk).lines().contains("Make it compact"));
    press(&mut ws, talk, "Make it comfortable");
    assert!(look(&ws).contains("comfortable"), "{}", look(&ws));
    let said = tree(&ws, talk).lines();
    assert!(said.contains("Each chat has two lines now"), "{said}");
    press(&mut ws, talk, "Make it compact");
    assert!(look(&ws).contains("console"));
    // Its other buttons are the shell's to hear.
    press(&mut ws, talk, "Show this week's chats");
    assert!(heard(&ws)[0].get("start_from").is_some());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn links_on_their_own_in_an_answer_are_buttons() {
    let at = ids().iter().position(|id| id == "star").unwrap() + 1;
    let view = format!(r#"example_chat {{ example = examples.list[{at}], link = "link" }}"#);
    let (_user, mut ws) = simple(&view, &[]);
    ws.take_outbox();
    press(&mut ws, SHELL, "Star Moonframe on GitHub");
    press(&mut ws, SHELL, "Unhinged");
    let heard = heard(&ws);
    assert_eq!(
        heard[0],
        Data::map([
            ("msg", "link".into()),
            ("url", "https://github.com/moonframehq/moonframe".into()),
        ])
    );
    assert!(matches!(
        heard[1].get("url"),
        Some(Data::String(url)) if url.starts_with("https://x.com/intent/post?text=I%20told")
    ));
    sound(&mut ws, "links");
}

#[test]
fn a_launcher_offers_the_examples_until_hidden() {
    let view = r#"use "simple-chat" { app = app, seat = 1, launcher = true }"#;
    let welcome = "shell/agent-chat#talk-1/simple-welcome#welcome";
    let (_user, mut ws) = simple(view, &[]);
    let see = format!("Browse {} more examples", ids().len() - 6);
    let offered =
        |ws: &Workspace| ws.slot(welcome).is_some() && tree(ws, welcome).lines().contains(&see);
    assert!(offered(&ws));
    press(&mut ws, welcome, &see);
    // It asked for room as it showed.
    assert_eq!(heard(&ws), ["welcome".into(), "examples".into()]);
    ws.set_host("chat", service(&["offers"]));
    assert!(offered(&ws));

    let with = |key: &str, value: Data| {
        let Data::Map(mut chat) = service(&[]) else {
            unreachable!()
        };
        chat.insert(key.to_owned(), value);
        Data::Map(chat)
    };
    let chat = |cwd: &str| {
        let chat = Data::map([("id", "a".into()), ("cwd", cwd.into())]);
        with("chats", Data::List(vec![chat]))
    };
    ws.set_host("chat", chat("/mods/window-1"));
    assert!(offered(&ws));
    // The hidden one that finds ideas at each launch is no chat of theirs.
    ws.set_host("chat", chat("/ideas"));
    assert!(offered(&ws));
    ws.set_host(
        "chat",
        with("history", Data::map([("total", Data::Integer(3))])),
    );
    assert!(offered(&ws));
    let Some(Data::Map(mut examples)) = service(&[]).get("examples").cloned() else {
        unreachable!()
    };
    examples.insert("hidden".to_owned(), true.into());
    ws.set_host("chat", with("examples", Data::Map(examples)));
    assert!(!offered(&ws));
    ws.set_host("chat", service(&[]));
    assert!(offered(&ws));
}

/// What drawing an example's conversation costs, each one's own:
/// `cargo test --release -p moonframe-core conversation_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn conversation_cost() {
    const ROUNDS: usize = 2000;
    let gallery = "example_gallery { examples = examples.list, round = app.chat.round }";
    let mut views = vec![("the list of them".to_owned(), gallery.to_owned())];
    for (index, id) in ids().into_iter().enumerate() {
        let at = index + 1;
        let view = format!(
            r#"example_chat {{ example = examples.list[{at}], link = "link", round = app.chat.round }}"#
        );
        views.push((id, view));
    }
    for (id, view) in views {
        let (_user, mut ws) = simple(&view, &[]);
        // Something new each time, so that it is drawn again.
        let rounds = ["a", "b"].map(|round| {
            let Data::Map(mut chat) = service(&[]) else {
                unreachable!()
            };
            chat.insert("round".to_owned(), round.into());
            Data::Map(chat)
        });
        let mut took = Vec::new();
        for round in 0..ROUNDS + 50 {
            let chat = rounds[round % 2].clone();
            let started = std::time::Instant::now();
            ws.set_host("chat", chat);
            if round >= 50 {
                took.push(started.elapsed());
            }
        }
        assert!(ws.problems().is_empty(), "{id}: {:?}", ws.problems());
        took.sort();
        let (p50, p95) = (took[ROUNDS / 2], took[ROUNDS * 95 / 100]);
        println!("{id}: p50 {p50:?}, p95 {p95:?}");
    }
}

/// What a window's Luau takes to answer a message and draw it again. Layout
/// and paint come after, and are not in it. In a release build:
/// `cargo test --release -p moonframe-core --lib window_cost -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, run by hand"]
fn window_cost() {
    const ROUNDS: usize = 2000;
    let weigh = |value| Data::map([("weigh", "time".into()), ("value", Data::Integer(value))]);
    let go = |from: &str| Data::map([("move", "login".into()), ("from", from.into())]);
    let open = || Data::map([("open", "otto".into())]);
    let said = |at| Data::map([("said", Data::Integer(at))]);
    let answer = Data::map([("decision", "login".into()), ("answer", "yes".into())]);
    // What opens a part of a window, then two messages which each draw it
    // differently from the other.
    let windows = [
        ("offers", None, [weigh(0), weigh(5)]),
        ("factory", None, [go("review"), go("plan")]),
        ("mission", None, [open(), open()]),
        ("mission", Some(Data::map([("view", "map".into())])), [
            said(2),
            said(1),
        ]),
        ("morning", None, [
            answer,
            Data::map([("undo", "login".into())]),
        ]),
    ];
    for (id, first, messages) in windows {
        let shown = format!("received:example-{id}#shown");
        let view = format!(r#"ui.mount {{ "received:example-{id}", id = "shown" }}"#);
        let (_user, mut ws) = simple(&view, &[id.to_owned()]);
        let part = if first.is_some() {
            "map"
        } else {
            "window"
        };
        if let Some(first) = first {
            ws.send(&shown, &shown, first);
        }
        let drawn = messages.clone().map(|message| {
            ws.send(&shown, &shown, message);
            tree(&ws, &shown).lines()
        });
        assert_ne!(drawn[0], drawn[1], "{id}: nothing was drawn again");
        let mut took = Vec::new();
        for round in 0..ROUNDS + 50 {
            let message = messages[round % 2].clone();
            let started = std::time::Instant::now();
            ws.send(&shown, &shown, message);
            if round >= 50 {
                took.push(started.elapsed());
            }
        }
        assert!(ws.problems().is_empty(), "{id}: {:?}", ws.problems());
        took.sort();
        let (p50, p95) = (took[ROUNDS / 2], took[ROUNDS * 95 / 100]);
        println!("{id} {part}: p50 {p50:?}, p95 {p95:?}");
    }
}
