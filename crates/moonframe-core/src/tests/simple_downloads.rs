//! Simulate targeted provider replies and dispatch real Downloads controls.
//! No native provider starts and no qBittorrent server is contacted.
use {
    super::{
        plugin_packages::{Opened, data, host, sent, simple, tell, words},
        *,
    },
    crate::{Input, WindowState},
    serde_json::{Value, json},
    std::time::Instant,
};

const SHOWN: &str = "downloads#shown";
const PROVIDER: &str = "provider:torrent";
const HASH: &str = "1111111111111111111111111111111111111111";

fn page(selected: bool) -> Value {
    let row = json!({
        "id":HASH, "name":"Private archive", "size":"4.0 GiB", "progress":0.4, "percent":"40%",
        "down":"1.0 MiB/s", "up":"3.0 KiB/s", "eta":"7m",
        "status":"Downloading", "icon":"arrow-down", "tone":"accent",
    });
    let mut page = json!({
        "version":"v5", "api":"2.11", "connection":"connected", "alt":false,
        "down":"7.0 MiB/s", "up":"3.0 KiB/s", "free":"5.0 GiB", "peers":4,
        "filter":"all", "sort":"name", "descending":false, "total":1,
        "count":1, "offset":0, "rows":[row],
    });
    if selected {
        page["selected"] = json!({
            "row":row,"control":"pause","general":[["Save path","/private/path"]],
            "download":"Unlimited","upload":"Unlimited","ratio":"global","minutes":"global",
            "inactive":"none","seeds":3,"peers":1,"tags":"personal",
        });
    }
    json!({"page":page})
}

fn find<T>(node: &Node, visit: &impl Fn(&Node) -> Option<T>) -> Option<T> {
    visit(node).or_else(|| match node {
        Node::Stack(stack) => stack.children.iter().find_map(|child| find(child, visit)),
        _ => None,
    })
}

#[track_caller]
fn control(ws: &Workspace, name: &str, value: Option<&str>) -> Action {
    find(ws.slot(SHOWN).unwrap().view().unwrap(), &|node| {
        let action = match node {
            Node::Button(b) if !b.disabled => b.action.as_ref()?,
            Node::Stack(s) => s.action.as_ref()?,
            _ => return None,
        };
        let Action::Send { msg, .. } = action else {
            return None;
        };
        (msg.get("action")?.as_str()? == name && msg.get("value").and_then(Data::as_str) == value)
            .then(|| action.clone())
    })
    .unwrap_or_else(|| panic!("no {name} {value:?} in {}", words(ws, SHOWN)))
}

#[track_caller]
fn click(ws: &mut Workspace, name: &str, value: Option<&str>) {
    let action = control(ws, name, value);
    ws.dispatch(SHOWN, &action);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn enter(ws: &mut Workspace, id: &str, text: &str) {
    let change = find(ws.slot(SHOWN).unwrap().view().unwrap(), &|node| {
        let Node::Input(field) = node else {
            return None;
        };
        (field.id.as_deref() == Some(id)).then(|| field.change.clone().unwrap())
    })
    .unwrap();
    ws.send(SHOWN, SHOWN, Input::message(&change, text));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[track_caller]
fn request(ws: &mut Workspace, mut expected: Value) -> String {
    let messages: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == "torrent")
        .collect();
    let [(_, from, msg)] = messages.as_slice() else {
        panic!("{messages:?}")
    };
    assert_eq!(from, SHOWN);
    let token = msg.get("request").unwrap().as_str().unwrap();
    expected["request"] = json!(token);
    assert_eq!(*msg, data(expected));
    token.to_owned()
}

#[track_caller]
fn reply(ws: &mut Workspace, expected: Value, mut answer: Value) {
    answer["request"] = json!(request(ws, expected));
    tell(ws, PROVIDER, SHOWN, answer);
    assert!(sent(ws, "torrent").is_empty());
}

fn login(writable: bool) -> Opened {
    let (user, mut ws) = simple("downloads");
    host(&mut ws, "torrent", page(true));
    assert!(sent(&mut ws, "torrent").is_empty());
    tell(&mut ws, SHELL, SHELL, json!({"activity":"downloads"}));
    reply(
        &mut ws,
        json!({"action":"describe"}),
        json!({"server":"https://private.example","writable":writable}),
    );
    assert!(words(&ws, SHOWN).contains("Connect"));
    assert!(!words(&ws, SHOWN).contains("Private archive"));
    (user, ws)
}

fn credential(ws: &Workspace, name: &str) -> Input {
    find(ws.slot(SHOWN).unwrap().view().unwrap(), &|node| {
        let Node::Input(field) = node else {
            return None;
        };
        (field.change.as_ref()?.get("credential")?.as_str()? == name).then(|| field.clone())
    })
    .unwrap()
}

#[test]
fn disconnect_during_sign_in_replaces_both_host_owned_fields() {
    let (_user, mut ws) = login(true);
    let ids =
        |ws: &Workspace| ["username", "password"].map(|name| credential(ws, name).id.unwrap());
    let before = ids(&ws);
    click(&mut ws, "connect", None);
    click(&mut ws, "disconnect", None);
    for (old, new) in before.into_iter().zip(ids(&ws)) {
        assert_ne!(old, new);
    }
}

fn open(writable: bool) -> Opened {
    let (user, mut ws) = login(writable);
    // Host-owned fields send keystrokes directly to Rust. The activity
    // receives no edit, and even a live view tree hides the secret.
    for (name, text) in [("username", "demo"), ("password", "fake-secret")] {
        let field = credential(&ws, name);
        assert_eq!(field.secret, name == "password");
        assert!(field.value.is_none());
        assert_eq!(field.to.as_deref(), Some(PROVIDER));
        ws.dispatch(SHOWN, &Action::Send {
            to: field.to,
            msg: Input::message_at(field.change.as_ref().unwrap(), text, text.len()),
        });
        assert_eq!(sent(&mut ws, "torrent"), [data(json!({
            "credential":name, "for_server":"https://private.example", "value":text, "caret":text.len()
        }))]);
    }
    let live = |_: &str, id: &str| id.starts_with("dl-password").then(|| "fake-secret".into());
    let tree = ws.view_tree(SHOWN, &|_| true, &live).unwrap();
    assert!(!format!("{tree:?} {:?}", ws.view_context(SHOWN)).contains("fake-secret"));
    assert!(ws.agent_view(SHOWN).is_err());
    click(&mut ws, "connect", None);
    reply(&mut ws, json!({"action":"connect"}), page(false));
    assert!(words(&ws, SHOWN).contains("7.0 MiB/s"));
    (user, ws)
}

fn select(ws: &mut Workspace) {
    click(ws, "select", Some(HASH));
    reply(ws, json!({"action":"select","value":HASH}), page(true));
    assert!(words(ws, SHOWN).contains("/private/path"));
}

#[test]
fn search_sort_filter_and_inspect_only_the_selected_hash() {
    let (_user, mut ws) = open(true);
    enter(&mut ws, "dl-query", "tag:personal");
    assert!(sent(&mut ws, "torrent").is_empty());
    click(&mut ws, "query", None);
    reply(
        &mut ws,
        json!({"action":"query","value":"tag:personal"}),
        page(false),
    );
    for (name, value) in [("filter", "downloading"), ("sort", "down")] {
        click(&mut ws, name, Some(value));
        reply(&mut ws, json!({"action":name,"value":value}), page(false));
    }
    select(&mut ws);
    for (tab, row, label) in [
        (
            "trackers",
            json!({"host":"tracker.example","status":"Working","next":"","seeds":"6","leeches":"2"}),
            "tracker.example",
        ),
        (
            "peers",
            json!({"address":"192.0.2.1:80","client":"Fake","percent":"55%","connection":"BT","encryption":"RC4","down":"1 MiB/s","up":"0 B/s"}),
            "192.0.2.1",
        ),
        (
            "files",
            json!({"name":"private.iso","priority":"Normal","percent":"12%","size":"2 GiB"}),
            "private.iso",
        ),
    ] {
        click(&mut ws, tab, None);
        let mut next = page(true);
        next["page"]["detail"] = json!({"tab":tab,"rows":[row],"total":1,"offset":0});
        reply(&mut ws, json!({"action":tab,"hash":HASH}), next);
        assert!(words(&ws, SHOWN).contains(label));
    }
    click(&mut ws, "back", None);
    reply(&mut ws, json!({"action":"back"}), page(false));
    for (tab, row, label) in [
        (
            "server",
            json!(["Download limit", "Unlimited"]),
            "Download limit",
        ),
        (
            "rules",
            json!({"name":"Linux","enabled":true,"feeds":2,"category":"Images"}),
            "Linux",
        ),
    ] {
        click(&mut ws, tab, None);
        let mut next = page(false);
        next["page"]["detail"] = json!({"tab":tab,"rows":[row],"total":1,"offset":0});
        reply(&mut ws, json!({"action":tab}), next);
        assert!(words(&ws, SHOWN).contains(label));
    }
}

#[test]
fn only_fresh_confirmations_change_one_transfer() {
    let (_user, mut ws) = open(true);
    select(&mut ws);
    click(&mut ws, "pause", None);
    let stale = control(&ws, "pause", None);
    click(&mut ws, "cancel", None);
    ws.dispatch(SHOWN, &stale);
    assert!(sent(&mut ws, "torrent").is_empty());
    click(&mut ws, "pause", None);
    assert!(sent(&mut ws, "torrent").is_empty());
    click(&mut ws, "pause", None);
    let mut paused = page(true);
    paused["page"]["selected"]["control"] = json!("resume");
    reply(&mut ws, json!({"action":"pause","hash":HASH}), paused);
    click(&mut ws, "resume", None);
    assert!(sent(&mut ws, "torrent").is_empty());
    click(&mut ws, "resume", None);
    reply(&mut ws, json!({"action":"resume","hash":HASH}), page(true));
    click(&mut ws, "download-limit", None);
    assert!(words(&ws, SHOWN).contains("whole number"));
    enter(&mut ws, "dl-limit", "256");
    click(&mut ws, "download-limit", None);
    assert!(sent(&mut ws, "torrent").is_empty());
    click(&mut ws, "download-limit", None);
    reply(
        &mut ws,
        json!({"action":"download-limit","hash":HASH,"value":256}),
        page(true),
    );
    click(&mut ws, "disconnect", None);
    assert_eq!(sent(&mut ws, "torrent"), [Data::from("disconnect")]);
    assert!(!words(&ws, SHOWN).contains("Private archive"));
}

#[test]
fn no_agent_view_state_leak_or_forged_action_and_no_hidden_session() {
    let (_user, mut ws) = open(false);
    select(&mut ws);
    assert!(ws.agent_view(SHOWN).is_err());
    assert!(!words(&ws, SHOWN).contains("Pause"));
    let state = format!(
        "{:?} {:?}",
        ws.window_state("downloads", Some("shown")),
        ws.view_context(SHOWN)
    );
    for secret in [
        "Private archive",
        "private.example",
        HASH,
        "/private/path",
        "personal",
    ] {
        assert!(!state.contains(secret), "{state}");
    }
    let before = ws.slot(SHOWN).unwrap().action_revision(SHOWN);
    host(&mut ws, "torrent", json!({"other":123}));
    assert_eq!(before, ws.slot(SHOWN).unwrap().action_revision(SHOWN));
    for from in [PROVIDER, "provider:other", "window-1#shown"] {
        for action in ["connect", "refresh", "resume", "server", "files"] {
            ws.send(from,SHOWN,data(json!({"action":action,"click":"fake","hash":HASH,"url":"https://other.example"})));
        }
    }
    assert!(sent(&mut ws, "torrent").is_empty());
    ws.set_window(WindowState {
        hidden: true,
        ..WindowState::default()
    });
    assert!(
        ws.take_outbox()
            .iter()
            .any(|(to, from, msg)| to == "torrent"
                && from == "downloads#shown/downloads-presence#screen"
                && msg.as_str() == Some("disconnect"))
    );
    ws.set_window(WindowState::default());
    request(&mut ws, json!({"action":"describe"}));
    assert!(!words(&ws, SHOWN).contains("Private archive"));
}

#[test]
#[ignore = "release timing for a full page of private transfer rows"]
fn transfer_page_cost() {
    let (_user, mut ws) = open(true);
    let mut snapshot = page(false);
    let row = snapshot["page"]["rows"][0].clone();
    snapshot["page"]["rows"] = json!(
        (0..20)
            .map(|i| {
                let mut row = row.clone();
                row["id"] = json!(format!("{i:040x}"));
                row
            })
            .collect::<Vec<_>>()
    );
    snapshot["page"]["count"] = json!(5000);
    snapshot["page"]["total"] = json!(5000);
    let mut times = Vec::new();
    for n in 0..60 {
        click(&mut ws, "refresh", None);
        snapshot["request"] = json!(request(&mut ws, json!({"action":"refresh"})));
        snapshot["page"]["down"] = json!(format!("{n} MiB/s"));
        let msg = data(snapshot.clone());
        let start = Instant::now();
        ws.send(PROVIDER, SHOWN, msg);
        times.push(start.elapsed());
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    times.sort();
    println!(
        "20 transfers median {:?}, p95 {:?}",
        times[times.len() / 2],
        times[56]
    );
}

#[test]
fn a_generated_window_cannot_collect_downloads_through_app_text() {
    let (_user, mut ws) = open(true);
    select(&mut ws);
    host(
        &mut ws,
        "chat",
        json!({"available":true,"list_only_mods":["window-*"],"chats":[]}),
    );
    let target = crate::TextOf::Mod(SHOWN.into());
    let read = ws
        .drawn_text_for("window-1#shown", &target)
        .unwrap_or_default();
    assert!(
        !read.contains("Private archive") && !read.contains("/private/path"),
        "{read}"
    );
}
