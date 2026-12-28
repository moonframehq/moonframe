//! Simple's Chat List plugin (`examples/plugins/chat-list`): a navigation that,
//! once picked, takes the place of the activity bar and leads to all of it.
use {
    super::{
        plugin_packages::{Opened, data, simple as open},
        simple_plugins::sized,
        *,
    },
    crate::SHELL,
    serde_json::{Value, json},
};

const LIST: &str = "chat-list#navigation";

fn chat(number: u32, status: &str) -> Value {
    json!({
        "id": format!("c{number}"), "owner": SHELL, "cwd": format!("/mods/window-{number}"),
        "status": "live", "created": number,
        "view": { "title": format!("Chat {number}"), "status": status },
    })
}

/// Simple with these chats and the plugin picked.
fn with(chats: &[Value]) -> Opened {
    let (dir, mut ws) = open("chat-list");
    sized(&mut ws, 1100, 700);
    publish(&mut ws, "chat-list", chats);
    (dir, ws)
}

fn publish(ws: &mut Workspace, navigation: &str, chats: &[Value]) {
    let service =
        json!({ "available": true, "chats": chats, "interface": { "navigation": navigation } });
    ws.set_host("chat", data(service));
    fine(ws);
}

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// The words of each line, joined, in order.
fn lines(ws: &Workspace) -> Vec<String> {
    fn walk(node: &Node, out: &mut Vec<String>) {
        match node {
            Node::Text(text) => out.push(text.text.to_string()),
            Node::Stack(stack) => stack.children.iter().for_each(|child| walk(child, out)),
            _ => {},
        }
    }
    let list = ws.list(LIST, "lines").expect("the list");
    let words = |row| {
        let mut out = Vec::new();
        walk(row, &mut out);
        out.join(" ")
    };
    list.rows.iter().map(words).collect()
}

fn click(ws: &mut Workspace, msg: Value) {
    ws.send(LIST, LIST, data(msg));
    fine(ws);
}

fn shell(ws: &Workspace, key: &str) -> Option<Data> {
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    state.get(key).cloned()
}

#[test]
fn it_shows_only_once_picked() {
    let (_dir, mut ws) = with(&[]);
    assert_eq!(lines(&ws), ["New Chat", "Home", "Chats", "None yet"]);
    publish(&mut ws, "icons", &[]);
    assert!(ws.slot(LIST).is_none());
}

#[test]
fn favorites_come_first_then_the_newest_with_what_each_waits_on() {
    let mut asks = chat(1, "working");
    asks["waiting"] = true.into();
    asks["asks"] = "permission".into();
    asks["favorite"] = true.into();
    let mut failed = chat(2, "idle");
    failed["status"] = "failed".into();
    let elsewhere = json!({ "id": "x", "owner": "agents", "cwd": "/code", "status": "live" });
    let (_dir, ws) = with(&[asks, failed, chat(3, "working"), elsewhere]);
    assert_eq!(lines(&ws)[2..], [
        "Chats",
        "Chat 1 Permission",
        "Chat 3",
        "Chat 2 Failed"
    ]);
}

/// One at work in a git worktree has no window, whatever its folder is called.
#[test]
fn a_chat_in_a_worktree_is_listed_and_shows_with_no_window() {
    let mut tree = chat(4, "idle");
    tree["cwd"] = "/code/worktrees/window-3".into();
    let (_dir, mut ws) = with(&[tree]);
    assert_eq!(lines(&ws)[2..], ["Chats", "Chat 4"]);
    click(&mut ws, json!({ "ask": { "chat": "c4", "window": 0 } }));
    let Some(Data::List(chats)) = shell(&ws, "chats") else {
        panic!("no chats");
    };
    assert_eq!(chats[0].get("chat"), Some(&"c4".into()));
    assert_eq!(chats[0].get("window"), Some(&Data::Integer(0)));
}

#[test]
fn only_open_pull_requests_show_each_once() {
    let pull = |number: u32, state: &str| json!({ "url": format!("https://github.com/o/r/pull/{number}"), "repo": "o/r", "number": number, "state": state });
    let mut one = chat(1, "idle");
    one["view"]["pull_requests"] = json!([pull(7, "Created"), pull(8, "Created")]);
    let mut two = chat(2, "idle");
    two["view"]["pull_requests"] = json!([pull(7, "Pushed")]);
    // Its chat merged one the other only made, before or after it in the list.
    let mut three = chat(3, "idle");
    three["view"]["pull_requests"] =
        json!([pull(8, "Merged"), pull(9, "Created"), pull(10, "Reopened")]);
    let mut zero = chat(0, "idle");
    zero["view"]["pull_requests"] = json!([pull(9, "Closed"), pull(10, "Closed")]);
    let (_dir, mut ws) = with(&[zero, one, two, three]);
    assert_eq!(lines(&ws)[7..], [
        "Pull Requests",
        "Chat 3 #10",
        "Chat 2 #7"
    ]);
    click(&mut ws, json!({ "fold": "chats" }));
    click(&mut ws, json!({ "fold": "pulls" }));
    assert_eq!(lines(&ws)[2..], ["Chats", "Pull Requests"]);
}

#[test]
fn an_old_chat_is_listed_while_it_shows() {
    let mut chats: Vec<Value> = (1..=40).map(|number| chat(number, "idle")).collect();
    chats[0]["view"]["pull_requests"] =
        json!([{ "url": "https://github.com/o/r/pull/7", "repo": "o/r", "number": 7 }]);
    let (_dir, mut ws) = with(&chats);
    let listed = |ws: &Workspace, title: &str| lines(ws).iter().any(|line| line == title);
    assert!(listed(&ws, "Chat 40") && listed(&ws, "All Chats…"));
    assert!(!listed(&ws, "Chat 1"));
    // Its pull request is there all the same.
    assert!(listed(&ws, "Chat 1 #7"));
    click(&mut ws, json!({ "ask": { "chat": "c1", "window": 1 } }));
    assert!(listed(&ws, "Chat 1"));
}

#[test]
fn a_click_shows_a_chat_home_the_earlier_ones_or_a_new_one() {
    let (_dir, mut ws) = with(&[chat(1, "idle")]);
    click(&mut ws, json!({ "ask": { "chat": "c1", "window": 1 } }));
    assert!(shell(&ws, "current").is_some_and(|now| now != Data::Nil));
    click(&mut ws, json!({ "ask": { "home": true } }));
    assert_eq!(shell(&ws, "home"), Some(true.into()));
    click(&mut ws, json!({ "ask": { "earlier": true } }));
    assert_eq!(shell(&ws, "history"), Some(true.into()));
    click(&mut ws, json!({ "ask": { "new": true } }));
    assert_eq!(shell(&ws, "history"), Some(false.into()));
    assert!(shell(&ws, "current").is_none_or(|now| now == Data::Nil));
}

#[test]
fn settings_open_and_only_web_links_do() {
    let (_dir, mut ws) = with(&[]);
    ws.take_requests();
    click(&mut ws, json!({ "settings": true }));
    click(&mut ws, json!({ "link": "file:///etc/passwd" }));
    click(&mut ws, json!({ "link": "https://github.com/o/r/pull/7" }));
    let sent = format!("{:?}", ws.take_requests());
    assert!(sent.contains("settings-chats"), "{sent}");
    assert!(
        sent.contains("pull/7") && !sent.contains("passwd"),
        "{sent}"
    );
}
