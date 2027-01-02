//! Simple with long conversations: what draws beside them reads `app.chat`
//! itself. Given it as a prop, a component copies every chat for each word
//! an agent writes, and draws nothing past 10,000 values.

use {
    super::*,
    crate::{AppLayer, Persist as _, Roots, SHELL},
};

const IDEAS: &str = "shell/simple-ideas#ideas";

fn simple(user: &Path) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = vec![root.join("examples/projects")];
    let roots = Roots::profile(root.join("app"), packages, Some(app), None, user.to_owned());
    Workspace::open(roots, false)
}

/// A chat of `rows` answers; `waiting`, it asks the user something.
fn chat(id: &str, cwd: &str, status: &str, rows: &[String], waiting: bool) -> Data {
    let row = |(index, text): (usize, &String)| {
        Data::map([
            ("type", "answer".into()),
            ("key", format!("a{index}").into()),
            ("text", text.as_str().into()),
        ])
    };
    let asked = Data::map([
        ("id", Data::Integer(1)),
        ("title", "Run the tests".into()),
        ("options", Data::List(Vec::new())),
    ]);
    let permissions = waiting.then_some(asked).into_iter().collect();
    let view = Data::map([
        ("status", status.into()),
        ("title", format!("Trip {id}").into()),
        ("accepts", true.into()),
        (
            "rows",
            Data::List(rows.iter().enumerate().map(row).collect()),
        ),
        ("permissions", Data::List(permissions)),
    ]);
    Data::map([
        ("id", id.into()),
        ("owner", SHELL.into()),
        ("cwd", cwd.into()),
        ("status", "live".into()),
        ("waiting", waiting.into()),
        ("created", Data::Integer(1_798_000_000_000)),
        ("view", view),
    ])
}

/// Four chats, more than a prop may hold together; `waiting`, the second
/// asks the user something.
fn long(waiting: bool) -> Vec<Data> {
    let rows = vec!["Said.".to_owned(); 1_500];
    ["a", "b", "c", "d"]
        .iter()
        .enumerate()
        .map(|(index, id)| {
            let cwd = format!("/mods/window-{}", index + 1);
            chat(id, &cwd, "idle", &rows, waiting && *id == "b")
        })
        .collect()
}

/// What an agent that wants a sign-in offers.
fn signed_out() -> Data {
    let method = Data::map([
        ("id", "oauth".into()),
        ("kind", "browser".into()),
        ("label", "Sign in with Claude".into()),
    ]);
    Data::map([
        ("agent", "claude".into()),
        ("name", "Claude".into()),
        ("auth", Data::map([("status", "signed_out".into())])),
        ("methods", Data::List(vec![method])),
    ])
}

fn publish(ws: &mut Workspace, chats: Vec<Data>) {
    publish_with(ws, chats, Data::Nil);
}

fn publish_with(ws: &mut Workspace, chats: Vec<Data>, setup: Data) {
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("agents", Data::List(vec!["claude".into()])),
        ("chats", Data::List(chats)),
        ("setup", setup),
    ]);
    ws.set_host("chat", service);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// What the ideas' own chat was told since the last call.
fn told(ws: &mut Workspace) -> Vec<Data> {
    (ws.take_outbox().into_iter())
        .filter(|(provider, from, _)| provider == "chat" && from == IDEAS)
        .map(|(.., msg)| msg)
        .collect()
}

#[test]
fn long_conversations_break_nothing_beside_them() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    publish(&mut ws, long(false));
    let open = Data::map([("chat", "a".into()), ("window", Data::Integer(1))]);
    ws.send(SHELL, SHELL, Data::map([("open", open)]));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    publish(&mut ws, long(true));
    let bar = ws
        .slot("shell/agent-chat#talk-1/asks-bar#asks-1")
        .and_then(|slot| slot.view());
    assert!(format!("{bar:?}").contains("Trip b would like to"));

    ws.send(SHELL, SHELL, "palette".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let palette = ws
        .slot("shell/simple-palette#palette")
        .and_then(|slot| slot.view());
    assert!(format!("{palette:?}").contains("Needs you"));

    ws.send(SHELL, SHELL, "home".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let home = ws
        .slot("shell/simple-home#home")
        .and_then(|slot| slot.view());
    assert!(format!("{home:?}").contains("Waiting for you"));
}

/// The words of a sign-in card, "" when it does not show.
fn card(ws: &Workspace, setup: &str) -> String {
    let form = format!("shell/agent-chat#talk-1/agent-setup#{setup}/sign-in#sign-in-claude");
    ws.slot(&form)
        .and_then(|slot| slot.view())
        .map_or_else(String::new, |view| format!("{view:?}"))
}

#[test]
fn long_conversations_break_no_sign_in() {
    // A new chat's: this computer's.
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let setup = Data::map([("looked", "ready".into()), ("sign_in", signed_out())]);
    publish_with(&mut ws, long(false), setup);
    assert!(card(&ws, "setup").contains("Sign in with Claude"));

    // The one the chat shown asks for.
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    publish(&mut ws, long(false));
    let open = Data::map([("chat", "a".into()), ("window", Data::Integer(1))]);
    ws.send(SHELL, SHELL, Data::map([("open", open)]));
    assert_eq!(card(&ws, "sign-in-1"), "");
    let mut chats = long(false);
    let Data::Map(shown) = &mut chats[0] else {
        panic!("a chat is a map");
    };
    shown.insert("sign_in".to_owned(), signed_out());
    publish(&mut ws, chats);
    assert!(card(&ws, "sign-in-1").contains("Sign in with Claude"));
}

#[test]
fn ideas_ask_with_the_chats_there_are_and_end_their_own() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let left = chat("old", "/user/ideas", "idle", &["No ideas.".into()], false);
    publish(&mut ws, vec![left]);
    let asked = told(&mut ws);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[0].get("close"), Some(&"old".into()));
    assert_eq!(asked[1].get("start"), Some(&"claude".into()));
    // Nobody sees this chat: it may only read.
    assert_eq!(asked[1].get("mode"), Some(&"plan".into()));

    let started = Data::map([
        ("reply", "ideas-start".into()),
        ("ok", true.into()),
        ("chat", "new".into()),
    ]);
    ws.send("provider:chat", IDEAS, started);
    let asked = told(&mut ws);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].get("chat"), Some(&"new".into()));
    let prompt = format!("{:?}", asked[0].get("prompt"));
    assert!(prompt.contains("none yet"), "{asked:?}");

    let answer = "IDEA: Plan a trip | Plan a weekend in Porto.".to_owned();
    publish(&mut ws, vec![chat(
        "new",
        "/user/ideas",
        "idle",
        &[answer],
        false,
    )]);
    let asked = told(&mut ws);
    assert_eq!(asked, [Data::map([("close", "new".into())])]);
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    assert!(format!("{:?}", state.get("ideas")).contains("Plan a weekend in Porto."));
}

#[test]
fn no_other_mod_can_have_ideas_start_an_agent() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let plan = Data::map([("agent", "claude".into()), ("mode", "bypass".into())]);
    let forged = Data::map([("ask", Data::Integer(1)), ("plan", plan)]);
    ws.send("settings-chats", IDEAS, forged.clone());
    assert_eq!(told(&mut ws), []);
    // The shell's own would be heard.
    ws.send(SHELL, IDEAS, forged);
    assert_eq!(told(&mut ws).len(), 1);
}

/// An idle chat that answered nothing, with a row for each of `kinds`.
fn silent(id: &str, kinds: &[&str]) -> Data {
    let row = |kind: &&str| {
        Data::map([
            ("type", (*kind).into()),
            ("key", (*kind).into()),
            ("level", "error".into()),
            ("text", "Claude needs you to sign in".into()),
        ])
    };
    let rows = Data::List(kinds.iter().map(row).collect());
    let view = Data::map([("status", "idle".into()), ("rows", rows)]);
    Data::map([
        ("id", id.into()),
        ("cwd", "/user/ideas".into()),
        ("status", "live".into()),
        ("view", view),
    ])
}

fn started(ws: &mut Workspace, id: &str) {
    let reply = Data::map([
        ("reply", "ideas-start".into()),
        ("ok", true.into()),
        ("chat", id.into()),
    ]);
    ws.send("provider:chat", IDEAS, reply);
    let asked = told(ws);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].get("prompt").is_some(), "{asked:?}");
}

#[test]
fn ideas_end_a_chat_whose_turn_ended_without_an_answer() {
    // Signed out, it says so; refusing or over its limit, it may say nothing.
    for ended in [
        &["user", "notice", "turn"][..],
        &["user", "turn"],
        &["user", "thought", "turn"],
        // A long turn, whose first rows are not shared.
        &["thought", "turn"],
    ] {
        let user = tempfile::tempdir().unwrap();
        let mut ws = simple(user.path());
        // One another version left ends too.
        publish(&mut ws, vec![silent("old", ended)]);
        let asked = told(&mut ws);
        assert_eq!(asked[0].get("close"), Some(&"old".into()), "{asked:?}");
        // Nobody else would end it, however its window goes.
        assert_eq!(asked[1].get("quiet"), Some(&true.into()), "{asked:?}");
        started(&mut ws, "new");
        // Something went wrong as it started, but it has yet to be asked.
        for working in [&["notice"][..], &["notice", "user"]] {
            publish(&mut ws, vec![silent("new", working)]);
            assert_eq!(told(&mut ws), [], "{working:?}");
        }
        publish(&mut ws, vec![silent("new", ended)]);
        let closed = Data::map([("close", "new".into())]);
        assert_eq!(told(&mut ws), [closed], "{ended:?}");
    }
}

/// The ideas alone, in a shell that stops drawing them at any message.
fn ideas_alone() -> tempfile::TempDir {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/simple/components");
    let shell = r#"
local simple_ideas = use "simple-ideas"
return mod {
  init = function() return { gone = false } end,
  update = function(state) state.gone = true; return state end,
  view = function(state)
    return ui.column { not state.gone and simple_ideas { id = "ideas", found = "ideas" } }
  end,
}
"#;
    let dir = app(&[]);
    write(dir.path(), "main.luau", shell);
    for name in ["simple-ideas", "simple-once", "quiet-chat"] {
        let file = format!("{name}.luau");
        let source = fs::read_to_string(from.join(&file)).unwrap();
        write(dir.path(), &format!("components/{file}"), &source);
    }
    dir
}

#[test]
fn ideas_no_longer_drawn_end_the_chat_they_asked() {
    // Before the provider says which chat it is, there is none to name.
    for (answered, closed) in [
        (true, vec![Data::map([("close", "new".into())])]),
        (false, vec![]),
    ] {
        let dir = ideas_alone();
        let mut ws = Workspace::open(dir.path().to_owned(), false);
        publish(&mut ws, vec![]);
        assert_eq!(told(&mut ws).len(), 1);
        if answered {
            started(&mut ws, "new");
        }
        ws.send(SHELL, SHELL, "drop".into());
        assert!(ws.slot(IDEAS).is_none());
        assert_eq!(told(&mut ws), closed);
    }
}

#[test]
fn ideas_end_the_chat_the_last_launch_asked() {
    let run = |step: &str| Data::map([("step", step.into()), ("chat", "old".into())]);
    // The first is as it was kept before a run had steps.
    for (run, closes) in [
        (Data::from("old"), true),
        (run("started"), true),
        (run("prompted"), true),
        (Data::map([("step", "starting".into())]), false),
    ] {
        let dir = ideas_alone();
        let memory = Memory::default();
        let kept = Data::map([
            ("launch", Data::Integer(3)),
            ("asked", Data::Integer(3)),
            ("run", run.clone()),
        ]);
        memory.save_state(&format!("mod:{IDEAS}"), &kept);
        let mut ws = Workspace::open_with(dir.path(), false, Some(Box::new(memory)));
        let closed = Data::map([("close", "old".into())]);
        assert_eq!(told(&mut ws).contains(&closed), closes, "{run:?}");
        // This one asks anew.
        publish(&mut ws, vec![]);
        let asked = told(&mut ws);
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(asked[0].get("start").is_some(), "{asked:?}");
    }
}

#[test]
fn ideas_are_asked_for_once_however_often_an_app_shows() {
    // As in a second window, nothing is saved.
    let (_dir, mut ws) = simple_plugins::simple(&["activity"]);
    simple_plugins::sized(&mut ws, 1100, 700);
    publish(&mut ws, vec![]);
    assert_eq!(told(&mut ws).len(), 1);
    started(&mut ws, "new");
    let working = || chat("new", "/user/ideas", "working", &[], false);
    for app in [Data::from("in-activity"), false.into()] {
        ws.send(SHELL, SHELL, Data::map([("activity", app.clone())]));
        publish(&mut ws, vec![working()]);
        let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
        let shown = state.get("app").cloned().unwrap_or(Data::Nil);
        assert_eq!(shown != Data::Nil, app != Data::from(false));
        assert_eq!(told(&mut ws), [], "{app:?}");
    }
    // Answered while an app shows, it ends all the same.
    ws.send(
        SHELL,
        SHELL,
        Data::map([("activity", "in-activity".into())]),
    );
    let answer = "IDEA: Plan a trip | Plan a weekend in Porto.".to_owned();
    publish(&mut ws, vec![chat(
        "new",
        "/user/ideas",
        "idle",
        &[answer],
        false,
    )]);
    assert_eq!(told(&mut ws), [Data::map([("close", "new".into())])]);
}
