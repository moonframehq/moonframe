//! Worktrees (`examples/plugins/worktrees`) in Simple: the sidebar lists each
//! worktree with its chat, and the shell starts chats and adds worktrees when
//! it asks, only as the user sends or presses Create.
use {
    super::{
        plugin_packages::{data, host, sent, simple, state, tell},
        *,
    },
    crate::SHELL,
    serde_json::{Value, json},
};

const PLUGIN: &str = "worktrees";
const PAGE: &str = "worktrees-settings";
const APP: &str = "/code/app";
const LOGIN: &str = "/trees/login";
const SEARCH: &str = "/trees/search";

fn projects(action: Value) -> Value {
    let tree = |path: &str, branch: &str| json!({ "path": path, "branch": branch, "primary": path == APP });
    let project = |path: &str, branch: &str, added: u32, trees: Value| {
        json!({
            "path": path, "name": "x", "home": "~", "branch": branch, "files": 0,
            "added": added, "deleted": 0, "ahead": 0, "behind": 0, "time": 60,
            "subject": "Last commit", "worktrees": trees,
        })
    };
    let trees = json!([
        tree(APP, "main"),
        tree(LOGIN, "login"),
        tree(SEARCH, "search")
    ]);
    json!({
        "available": true, "now": 3660, "action": action,
        "projects": [
            project(LOGIN, "login", 12, trees.clone()),
            project(APP, "main", 0, trees),
            project("/code/other", "main", 0, json!([{ "path": "/code/other", "branch": "main", "primary": true }])),
        ],
    })
}

/// A chat of the shell's at work in `cwd`.
fn chat(id: &str, cwd: &str, doing: &str, asks: &str) -> Value {
    json!({
        "id": id, "owner": SHELL, "cwd": cwd, "status": "live",
        "waiting": !asks.is_empty(), "asks": asks,
        "view": { "status": doing, "title": format!("Title of {id}"), "newest": "e" },
    })
}

fn chats(ws: &mut Workspace, chats: Value) {
    let service = json!({ "available": true, "default": "claude", "agents": ["claude"], "cwd": "/mods", "chats": chats });
    host(ws, "chat", service);
}

fn launch() -> (tempfile::TempDir, Workspace) {
    let (user, mut ws) = simple(PLUGIN);
    host(&mut ws, "projects", projects(Value::Null));
    chats(&mut ws, json!([]));
    ws.take_outbox();
    (user, ws)
}

fn texts(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Text(text) => out.push(text.text.to_string()),
        Node::Button(button) => out.push(button.label.clone()),
        Node::Stack(stack) => stack.children.iter().for_each(|child| texts(child, out)),
        Node::List(list) => list.rows.iter().for_each(|row| texts(row, out)),
        Node::Popover(popover) => popover.anchor.iter().for_each(|child| texts(child, out)),
        _ => {},
    }
}

/// The words the sidebar draws, in order.
fn words(ws: &Workspace) -> Vec<String> {
    let mut out = Vec::new();
    texts(ws.slot(PLUGIN).unwrap().view().unwrap(), &mut out);
    out
}

fn at(ws: &Workspace, word: &str) -> usize {
    let shown = words(ws);
    let place = shown.iter().position(|shown| shown == word);
    place.unwrap_or_else(|| panic!("no {word} in {shown:?}"))
}

fn has(ws: &Workspace, word: &str) -> bool {
    words(ws).iter().any(|shown| shown == word)
}

fn click(ws: &mut Workspace, msg: Value) {
    tell(ws, PLUGIN, PLUGIN, msg);
}

#[test]
fn worktrees_are_under_their_repository_with_their_chat() {
    let (_user, mut ws) = launch();
    chats(
        &mut ws,
        json!([
            chat("a", LOGIN, "idle", ""),
            // In a folder of the worktree.
            chat("b", "/trees/search/crates/core", "working", ""),
            chat("c", "/mods/window-1", "idle", ""),
        ]),
    );
    assert!(at(&ws, "app") < at(&ws, "Title of a"));
    assert!(
        at(&ws, "Title of a") < at(&ws, "main"),
        "the main one is last"
    );
    assert!(has(&ws, "Title of b") && !has(&ws, "Title of c"));
    // A repository with nothing under way waits, folded, at the end.
    assert!(at(&ws, "main") < at(&ws, "Other repositories"));
    assert!(!has(&ws, "other"));
    click(&mut ws, json!({ "fold": "others" }));
    assert!(has(&ws, "other"));
}

#[test]
fn by_status_what_needs_you_is_first() {
    let (_user, mut ws) = launch();
    chats(
        &mut ws,
        json!([
            chat("a", LOGIN, "working", ""),
            chat("b", SEARCH, "working", "permission"),
        ]),
    );
    click(&mut ws, json!({ "group": "status" }));
    assert!(at(&ws, "Needs you") < at(&ws, "Title of b"));
    assert!(at(&ws, "Permission") < at(&ws, "Working"));
    assert!(at(&ws, "Working") < at(&ws, "Title of a"));
    assert!(!has(&ws, "Quiet"), "an idle main checkout says nothing");
}

#[test]
fn a_search_finds_a_worktree_in_a_folded_group() {
    let (_user, mut ws) = launch();
    click(&mut ws, json!({ "search": true }));
    click(&mut ws, json!({ "msg": "query", "value": "OTHER" }));
    assert!(has(&ws, "other") && !has(&ws, "login"));
    click(&mut ws, json!({ "search": false }));
    assert!(has(&ws, "login"));
}

/// What the shell's new chat, `talk-<seat>`, sends as it starts.
fn start(ws: &mut Workspace) -> Option<Data> {
    let talk = "shell/agent-chat#talk-1";
    ws.send(talk, talk, data(json!({ "suggest": "Fix the login" })));
    let sends = sent(ws, "chat");
    sends.into_iter().find(|msg| msg.get("start").is_some())
}

#[test]
fn a_new_chat_in_a_worktree_starts_there_as_the_user_sends() {
    let (_user, mut ws) = launch();
    click(&mut ws, json!({ "new_in": LOGIN }));
    let early = sent(&mut ws, "chat");
    let begun = |msg: &Data| msg.get("start").is_some() || msg.get("warm").is_some();
    assert!(!early.iter().any(begun), "{early:?}");
    let sidebar = state(&ws, PLUGIN, "shell").unwrap();
    assert_eq!(sidebar.get("folder"), Some(&LOGIN.into()));

    let start = start(&mut ws).expect("the chat starts");
    assert_eq!(start.get("cwd"), Some(&LOGIN.into()));
    let Some(Data::String(brief)) = start.get("context") else {
        panic!("no brief: {start:?}");
    };
    assert!(
        brief.contains(LOGIN) && brief.contains("branch login of app"),
        "{brief}"
    );

    // It is this window's from then on, though it writes no window.
    let started = json!({ "started": 1, "chat": "z", "cwd": LOGIN, "prompt": "Fix the login" });
    ws.send(SHELL, SHELL, data(started));
    let sidebar = state(&ws, PLUGIN, "shell").unwrap();
    assert_eq!(sidebar.get("current"), Some(&"z".into()));
    assert_eq!(sidebar.get("folder"), None);
}

#[test]
fn a_folder_that_is_no_worktree_gets_no_chat() {
    let (_user, mut ws) = launch();
    click(&mut ws, json!({ "new_in": "/etc" }));
    assert_eq!(start(&mut ws), None);
}

#[test]
fn only_the_users_create_adds_a_worktree_and_a_chat_opens_there() {
    let (_user, mut ws) = launch();
    click(&mut ws, json!({ "add": APP }));
    assert!(sent(&mut ws, "projects").is_empty(), "it asks first");
    let Some(adding) = state(&ws, SHELL, "adding") else {
        panic!("no question");
    };
    let Some(Data::Integer(n)) = adding.get("n").cloned() else {
        panic!("{adding:?}");
    };
    let question = format!("shell/new-worktree#new-worktree-{n}");
    let say = |ws: &mut Workspace, msg: Value| ws.send(&question, &question, data(msg));

    say(&mut ws, json!({ "msg": "name", "value": "../up" }));
    say(&mut ws, json!("create"));
    assert!(sent(&mut ws, "projects").is_empty());

    say(&mut ws, json!({ "msg": "name", "value": "fix" }));
    // Enter in the field, which sends what it holds.
    say(&mut ws, json!({ "msg": "create", "value": "fix" }));
    let asks = sent(&mut ws, "projects");
    let [ask] = &asks[..] else {
        panic!("{asks:?}");
    };
    assert_eq!(ask.get("worktree"), Some(&"fix".into()));
    assert_eq!(ask.get("repo"), Some(&APP.into()));
    let Some(Data::String(id)) = ask.get("id") else {
        panic!("{ask:?}");
    };

    // Another's answer is not this one's.
    let made =
        |id: &str| json!({ "id": id, "action": "worktree", "ok": true, "path": "/made/fix" });
    host(&mut ws, "projects", projects(made("else")));
    assert!(state(&ws, SHELL, "adding").is_some());
    host(&mut ws, "projects", projects(made(id)));
    assert_eq!(state(&ws, SHELL, "adding"), None);
    let folder = state(&ws, SHELL, "folder").unwrap();
    assert_eq!(folder.get("path"), Some(&"/made/fix".into()));
    // Just added, it may not be listed yet.
    let start = start(&mut ws).expect("the chat starts");
    assert_eq!(start.get("cwd"), Some(&"/made/fix".into()));
}

#[test]
fn a_worktree_that_could_not_be_added_says_why() {
    let (_user, mut ws) = launch();
    click(&mut ws, json!({ "add": APP }));
    let adding = state(&ws, SHELL, "adding").unwrap();
    let Some(Data::Integer(n)) = adding.get("n").cloned() else {
        panic!("{adding:?}");
    };
    let question = format!("shell/new-worktree#new-worktree-{n}");
    ws.send(
        &question,
        &question,
        data(json!({ "msg": "name", "value": "login" })),
    );
    ws.send(&question, &question, data(json!("create")));
    let ask = sent(&mut ws, "projects").remove(0);
    let Some(Data::String(id)) = ask.get("id") else {
        panic!("{ask:?}");
    };
    let failed = json!({ "id": &**id, "action": "worktree", "ok": false, "error": "a branch named login exists" });
    host(&mut ws, "projects", projects(failed));
    let kept = ws.slot(&question).unwrap().state().unwrap().unwrap();
    assert_eq!(
        kept.get("problem"),
        Some(&"a branch named login exists".into())
    );
    assert!(
        state(&ws, SHELL, "adding").is_some(),
        "it can be tried again"
    );
}

#[test]
fn the_page_picks_the_marks_and_the_sidebar_keeps_only_those_it_draws() {
    let (_user, mut ws) = launch();
    let look = |ws: &Workspace, key: &str| {
        let kept = state(ws, PLUGIN, "look").unwrap().get(key).cloned();
        let shown = state(ws, PAGE, "look").unwrap().get(key).cloned();
        assert_eq!(kept, shown, "{key}");
        kept.unwrap()
    };
    assert_eq!(look(&ws, "set"), "dots".into());
    for set in ["solid", "outline", "tiles"] {
        tell(&mut ws, PAGE, PAGE, json!({ "set": set }));
        assert_eq!(look(&ws, "set"), set.into());
    }
    tell(&mut ws, PAGE, PAGE, json!({ "set": "sparkles" }));
    assert_eq!(look(&ws, "set"), "tiles".into());
    for (key, on) in [
        ("still", true),
        ("rail", true),
        ("counts", false),
        ("pulls", false),
    ] {
        tell(&mut ws, PAGE, PAGE, json!({ "flip": key }));
        assert_eq!(look(&ws, key), on.into());
    }
}

#[test]
fn a_row_opens_the_chat_that_asks_before_a_newer_one() {
    let (_user, mut ws) = launch();
    chats(
        &mut ws,
        json!([
            chat("new", LOGIN, "idle", ""),
            chat("old", LOGIN, "working", "permission"),
        ]),
    );
    assert!(has(&ws, "Title of old") && has(&ws, "Permission"));
    assert!(!has(&ws, "Title of new"));
}

#[test]
fn a_repository_with_one_checkout_gets_its_first_worktree() {
    const OTHER: &str = "/code/other";
    let (_user, mut ws) = launch();
    click(&mut ws, json!({ "menu": OTHER, "root": OTHER }));
    click(&mut ws, json!({ "act": "worktree" }));
    let adding = state(&ws, SHELL, "adding").expect("it asks for the branch");
    assert_eq!(adding.get("repo"), Some(&OTHER.into()));
}

#[test]
fn only_a_window_s_own_folder_gives_a_chat_its_number() {
    let there = "~/.local/state/moonframe/chats/00000000000000000000000000000000/window-4";
    for (cwd, window) in [
        ("/config/mods/window-4", 4),
        (there, 4),
        ("/trees/window-4", 0),
    ] {
        let (_user, mut ws) = launch();
        let started = json!({ "started": 1, "chat": "z", "cwd": cwd, "prompt": "Hi" });
        ws.send(SHELL, SHELL, data(started));
        let Some(Data::List(listed)) = state(&ws, SHELL, "chats") else {
            panic!("no chats");
        };
        let chat = listed
            .iter()
            .find(|chat| chat.get("chat") == Some(&"z".into()));
        let number = chat.and_then(|chat| chat.get("window"));
        assert_eq!(number, Some(&Data::Integer(window)), "{cwd}");
    }
}

#[test]
fn a_mod_can_neither_answer_the_question_nor_vouch_for_a_folder() {
    let (_user, mut ws) = launch();
    click(&mut ws, json!({ "add": APP }));
    let before = state(&ws, SHELL, "adding").expect("the question");
    let Some(Data::Integer(n)) = before.get("n").cloned() else {
        panic!("{before:?}");
    };
    let question = format!("shell/new-worktree#new-worktree-{n}");
    for (to, msg) in [
        (&*question, json!({ "msg": "create", "value": "junk" })),
        (
            SHELL,
            json!({ "add_worktree": "junk", "repo": APP, "id": "x" }),
        ),
        (SHELL, json!({ "worktree": "/etc" })),
    ] {
        ws.send(PLUGIN, to, data(msg));
        let problems = ws.problems();
        let mut told = problems.iter().filter(|(from, _)| *from == PLUGIN);
        assert!(
            told.any(|(_, error)| error.to_string().contains("is guarded")),
            "{to}: {problems:?}"
        );
        assert!(sent(&mut ws, "projects").is_empty(), "{to}");
    }
    assert_eq!(state(&ws, SHELL, "adding"), Some(before));
    assert_eq!(state(&ws, SHELL, "folder"), None);
}

#[test]
fn an_agent_being_installed_does_not_end_the_wait_for_the_worktree() {
    let (_user, mut ws) = launch();
    let service = json!({
        "available": true, "default": "claude", "agents": ["claude"], "cwd": "/mods", "chats": [],
        "setup": { "looked": true, "install": { "agent": "codex", "status": "running" } },
    });
    host(&mut ws, "chat", service);
    click(&mut ws, json!({ "new_in": "/etc" }));
    assert_eq!(start(&mut ws), None);
}
