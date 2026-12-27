//! `work-list`, a list of things to act on; `account-work`, which fills one
//! from GitHub; and Simple's shell, which hands an item to a chat.
use {
    super::{simple_plugins::simple, *},
    crate::{Roots, SHELL},
    serde_json::{Value, json},
};

const LIST: &str = "shell/work-list#w";
const WORK: &str = "shell/account-work#pulls";
const INNER: &str = "shell/account-work#pulls/work-list#list";

fn map(value: &Value) -> Data {
    match value {
        Value::Null => Data::Nil,
        Value::Bool(value) => (*value).into(),
        Value::Number(value) => value
            .as_i64()
            .map_or_else(|| value.as_f64().unwrap().into(), Data::Integer),
        Value::String(value) => value.as_str().into(),
        Value::Array(list) => Data::List(list.iter().map(map).collect()),
        Value::Object(fields) => Data::map(
            fields
                .iter()
                .map(|(name, value)| (name.as_str(), map(value))),
        ),
    }
}

/// A shell that draws `view` and keeps what it hears.
fn drawn(view: &str) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        &format!(
            r#"local work_list, account_work = use "work-list", use "account-work"
return mod {{
    init = function(previous) return previous or {{ heard = {{}} }} end,
    update = function(state, msg) table.insert(state.heard, msg) end,
    view = function(_, app) return {view} end,
}}"#
        ),
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ws = Workspace::open(
        Roots::new([root.join("app"), user.path().to_owned()]),
        false,
    );
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (user, ws)
}

fn text(ws: &Workspace, slot: &str) -> String {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    format!("{:?}", ws.slot(slot).unwrap().view().unwrap())
}

fn heard(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(SHELL).unwrap().state().unwrap())
}

const INVOICES: &str = r#"work_list { id = "w", title = "Invoices", words = { one = "invoice" },
    stages = { { id = "you", title = "Needs you" }, { id = "late", title = "Late", filter = true }, { id = "working", title = "In progress", working = true }, { id = "paid", title = "Paid" } },
    items = {
        { id = "rent", title = "Office rent", stage = "paid" },
        { id = "power", ref = "E412", title = "Harbour Power", why = "Due Friday", stage = "you", act = "Pay", ask = "Pay it on Friday?", choices = { { id = "plan", title = "On the due date", act = "Schedule", best = true } } },
        { id = "acme/app#7", title = "Northwind Phone", stage = "you", also = "late" },
    } }"#;

#[test]
fn a_filter_a_find_and_the_keys_go_by_what_shows() {
    let (_user, mut ws) = drawn(INVOICES);
    let tell = |ws: &mut Workspace, msg: Value| ws.send(LIST, LIST, map(&msg));
    // The first by the stages' order, not by the items'.
    tell(&mut ws, json!({ "move": 1 }));
    let state = |ws: &Workspace| format!("{:?}", ws.slot(LIST).unwrap().state().unwrap());
    assert!(state(&ws).contains("power"), "{}", state(&ws));
    tell(&mut ws, json!({ "only": "late" }));
    tell(&mut ws, json!({ "move": 1 }));
    assert!(state(&ws).contains("acme/app#7"));
    tell(&mut ws, json!("all"));
    tell(
        &mut ws,
        json!({ "msg": "find", "value": "nothing like it" }),
    );
    assert!(text(&ws, LIST).contains("No invoices with those words"));
}

#[test]
fn a_row_only_opens_and_a_choice_goes_to_what_draws_it() {
    let (_user, mut ws) = drawn(INVOICES);
    ws.send(LIST, LIST, map(&json!({ "open": "power" })));
    let view = text(&ws, LIST);
    assert!(view.contains("work-list-item") || view.contains("Pay it on Friday?"));
    assert!(heard(&ws).contains("open"));
    assert!(!heard(&ws).contains("choose"));
    ws.send(
        LIST,
        LIST,
        map(&json!({ "choose": "plan", "item": "power" })),
    );
    let heard = heard(&ws);
    assert!(
        heard.contains("choose") && heard.contains("plan"),
        "{heard}"
    );
    // Not another mod's to pick.
    let (_user, mut ws) = drawn(INVOICES);
    ws.send(
        "other",
        LIST,
        map(&json!({ "choose": "plan", "item": "power" })),
    );
    assert!(!self::heard(&ws).contains("choose"));
}

#[test]
fn the_keys_leave_an_item_the_filter_hides() {
    let (_user, mut ws) = drawn(INVOICES);
    ws.send(SHELL, "topic:work/chats", map(&json!({ "none": "c0" })));
    ws.send(LIST, LIST, map(&json!({ "open": "power" })));
    ws.send(LIST, LIST, "close".into());
    ws.send(LIST, LIST, map(&json!({ "only": "paid" })));
    ws.send(LIST, LIST, "work".into());
    assert!(ws.topic("work/ask").is_none());
    ws.send(LIST, LIST, map(&json!({ "move": 0, "enter": true })));
    ws.send(LIST, LIST, map(&json!({ "move": 0, "enter": true })));
    let state = format!("{:?}", ws.slot(LIST).unwrap().state().unwrap());
    assert!(
        state.contains("rent") && !state.contains("power"),
        "{state}"
    );
}

#[test]
fn only_an_app_that_takes_items_is_handed_one() {
    let (_user, mut ws) = drawn(INVOICES);
    ws.send(LIST, LIST, map(&json!({ "open": "power" })));
    assert!(!text(&ws, LIST).contains("Work on This"));
    ws.send(LIST, LIST, "work".into());
    assert!(ws.topic("work/ask").is_none());
    ws.send(SHELL, "topic:work/chats", map(&json!({ "none": "c0" })));
    assert!(text(&ws, LIST).contains("Work on This"));
    ws.send(LIST, LIST, "work".into());
    let ask = ws.topic("work/ask").cloned().expect("an ask");
    // The id is this list's own: another's `power` is something else.
    let key = ask.get("key").and_then(Data::as_str).unwrap();
    assert!(key.ends_with(":power") && key.len() > 12, "{key}");
    let (_other, mut second) = drawn(INVOICES);
    second.send(SHELL, "topic:work/chats", map(&json!({ "none": "c0" })));
    second.send(LIST, LIST, map(&json!({ "open": "power" })));
    second.send(LIST, LIST, "work".into());
    let theirs = second.topic("work/ask").unwrap().get("key").cloned();
    assert_ne!(theirs.as_ref().and_then(Data::as_str), Some(key));
    // The chat it was given shows, and only by that key.
    let chat = json!({ "available": true, "chats": [{ "id": "c1", "view": { "title": "Pay the harbour" } }] });
    ws.set_host("chat", map(&chat));
    ws.send(SHELL, "topic:work/chats", map(&json!({ "power": "c1" })));
    assert!(!text(&ws, LIST).contains("Pay the harbour"));
    let mut chats = serde_json::Map::new();
    chats.insert(key.to_owned(), "c1".into());
    ws.send(SHELL, "topic:work/chats", map(&Value::Object(chats)));
    assert!(text(&ws, LIST).contains("Pay the harbour"));
    let words = ask.get("text").and_then(Data::as_str).unwrap();
    assert!(words.contains("Harbour Power") && words.contains("Due Friday"));
}

/// What `account-work` asked GitHub since: each request, with its id.
fn asked(ws: &mut Workspace) -> Vec<(Data, Data)> {
    let mut out = ws.take_outbox();
    out.retain(|(to, ..)| to == "accounts");
    out.into_iter()
        .map(|(_, from, msg)| {
            assert_eq!(from, WORK);
            (
                msg.get("id").cloned().unwrap(),
                msg.get("request").cloned().unwrap(),
            )
        })
        .collect()
}

fn answer(ws: &mut Workspace, id: &Data, status: i64, body: &Value) {
    let told = Data::map([
        ("reply", id.clone()),
        ("ok", true.into()),
        ("status", Data::Integer(status)),
        ("body", map(body)),
    ]);
    ws.send("provider:accounts", WORK, told);
}

fn pull(number: i64, author: &str, reviewer: Option<&str>) -> Value {
    let asked: Vec<Value> = reviewer
        .iter()
        .map(|name| json!({ "requestedReviewer": { "login": name } }))
        .collect();
    json!({
        "kind": "PullRequest", "id": format!("n{number}"), "number": number,
        "title": format!("Change {number}"), "state": "OPEN", "isDraft": false,
        "url": format!("https://github.com/harbor/desk/pull/{number}"),
        "updatedAt": "2026-12-24T09:00:00Z", "headRefOid": format!("head{number}"),
        "baseRefName": "main", "author": { "login": author },
        "repository": { "nameWithOwner": "harbor/desk", "viewerPermission": "WRITE", "viewerDefaultMergeMethod": "SQUASH" },
        "reviewRequests": { "nodes": asked },
    })
}

fn stands(number: i64, merge: &str, mergeable: &str, checks: &str) -> Value {
    json!({ "id": format!("n{number}"), "headRefOid": format!("head{number}"), "mergeable": mergeable, "mergeStateStatus": merge,
        "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "state": checks } } }] } })
}

/// The rest of one, as it was at the commit `head`.
fn one(number: i64, head: &str) -> Value {
    json!({ "data": { "node": { "id": format!("n{number}"), "headRefOid": head,
        "bodyText": format!("Text of {head}") } } })
}

fn page(nodes: &[Value], next: Option<&str>) -> Value {
    json!({ "data": { "viewer": { "login": "me" }, "search": {
        "issueCount": 60, "pageInfo": { "hasNextPage": next.is_some(), "endCursor": next }, "nodes": nodes } } })
}

/// `account-work` with four of the user's pull requests and one to review.
fn read() -> (tempfile::TempDir, Workspace) {
    let (user, mut ws) = drawn(r#"account_work { id = "pulls" }"#);
    let first = asked(&mut ws);
    assert_eq!(first.len(), 2, "the user's own, and those to review");
    let mine: Vec<Value> = (1..=4).map(|number| pull(number, "me", None)).collect();
    answer(&mut ws, &first[0].0, 200, &page(&mine, None));
    answer(
        &mut ws,
        &first[1].0,
        200,
        &page(&[pull(5, "mina", Some("me"))], None),
    );
    let stand = asked(&mut ws);
    assert_eq!(stand.len(), 2);
    let how = json!({ "data": { "nodes": [
        stands(1, "CLEAN", "MERGEABLE", "SUCCESS"),
        stands(2, "UNSTABLE", "MERGEABLE", "FAILURE"),
        stands(3, "DIRTY", "CONFLICTING", "SUCCESS"),
        stands(4, "BLOCKED", "MERGEABLE", "PENDING"),
    ] } });
    answer(&mut ws, &stand[0].0, 200, &how);
    (user, ws)
}

#[test]
fn pull_requests_say_why_they_need_the_user() {
    let (_user, ws) = read();
    let props = text(&ws, INNER);
    for why in [
        "No review needed, checks passed",
        "Checks failed",
        "Conflicts with main",
        "Checks are running",
        "mina asked for your review",
    ] {
        assert!(props.contains(why), "{why}: {props}");
    }
    // Nothing private is in the state, which is kept on disk.
    let state = format!("{:?}", ws.slot(WORK).unwrap().state().unwrap());
    assert!(!state.contains("Change"), "{state}");
}

/// GitHub's search says so, however many others are asked before the user.
#[test]
fn a_review_owed_is_one_even_when_the_user_is_not_named() {
    let (_user, mut ws) = drawn(r#"account_work { id = "pulls" }"#);
    let first = asked(&mut ws);
    let review = page(&[pull(5, "mina", Some("a-team"))], None);
    answer(&mut ws, &first[1].0, 200, &review);
    assert!(text(&ws, INNER).contains("mina asked for your review"));
    for (search, owed) in [
        ("org:acme review-requested:@me", true),
        ("-review-requested:@me", false),
        ("review-requested:@me OR label:bug", false),
        ("NOT review-requested:@me", false),
    ] {
        let view = format!(r#"account_work {{ id = "pulls", search = "{search}" }}"#);
        let (_user, mut ws) = drawn(&view);
        let first = asked(&mut ws);
        let found = page(&[pull(5, "mina", Some("a-team"))], None);
        answer(&mut ws, &first[0].0, 200, &found);
        let says = text(&ws, INNER).contains("mina asked for your review");
        assert_eq!(says, owed, "{search}");
    }
}

#[test]
fn a_merge_takes_what_was_read_and_shows_why_it_was_refused() {
    let (_user, mut ws) = read();
    ws.send(INNER, INNER, map(&json!({ "open": "harbor/desk#1" })));
    let rest = asked(&mut ws);
    assert_eq!(rest.len(), 1, "the rest of it");
    let choose = json!({ "choose": "merge", "item": "harbor/desk#1" });
    // Not before what is merged was shown.
    ws.send(INNER, WORK, map(&choose));
    assert!(asked(&mut ws).is_empty());
    answer(&mut ws, &rest[0].0, 200, &one(1, "head1"));
    ws.send(INNER, WORK, map(&choose));
    let sent = asked(&mut ws);
    assert_eq!(sent.len(), 1);
    let (id, request) = &sent[0];
    let field = |name: &str| request.get(name).and_then(Data::as_str);
    assert_eq!(field("method"), Some("PUT"));
    assert_eq!(field("path"), Some("/repos/harbor/desk/pulls/1/merge"));
    let body = request.get("body").unwrap();
    assert_eq!(body.get("sha").and_then(Data::as_str), Some("head1"));
    assert_eq!(
        body.get("merge_method").and_then(Data::as_str),
        Some("squash")
    );
    // Once is enough.
    ws.send(INNER, WORK, map(&choose));
    assert!(asked(&mut ws).is_empty());
    answer(
        &mut ws,
        id,
        409,
        &json!({ "message": "Head branch was modified." }),
    );
    let props = text(&ws, INNER);
    assert!(props.contains("Head branch was modified."));
    ws.send(INNER, WORK, map(&choose));
    let again = asked(&mut ws);
    answer(&mut ws, &again[0].0, 200, &json!({ "merged": true }));
    assert_eq!(asked(&mut ws).len(), 2, "read anew");
}

#[test]
fn what_was_pushed_since_is_shown_before_it_is_merged() {
    let (_user, mut ws) = read();
    ws.send(INNER, INNER, map(&json!({ "open": "harbor/desk#1" })));
    let rest = asked(&mut ws);
    answer(&mut ws, &rest[0].0, 200, &one(1, "head1"));
    assert!(text(&ws, INNER).contains("Text of head1"));
    ws.send(INNER, WORK, "refresh".into());
    let find = asked(&mut ws);
    let mut pushed = pull(1, "me", None);
    pushed["headRefOid"] = "new".into();
    answer(&mut ws, &find[0].0, 200, &page(&[pushed], None));
    let next = asked(&mut ws);
    assert_eq!(next.len(), 2, "the one open, and how it stands");
    assert!(!text(&ws, INNER).contains("Text of head1"));
    let choose = json!({ "choose": "merge", "item": "harbor/desk#1" });
    ws.send(INNER, WORK, map(&choose));
    assert!(asked(&mut ws).is_empty(), "its checks are not there yet");
    // Pushed to once more, between the list and this.
    let step = |of: &Data| format!("{of:?}").contains("one");
    let (reading, _) = next.iter().find(|(id, _)| step(id)).unwrap();
    answer(&mut ws, reading, 200, &one(1, "newer"));
    assert!(text(&ws, INNER).contains("Text of newer"));
    assert_eq!(asked(&mut ws).len(), 1, "how the newer one stands");
    ws.send(INNER, WORK, map(&choose));
    let (_, request) = asked(&mut ws).remove(0);
    let sha = request.get("body").and_then(|body| body.get("sha"));
    assert_eq!(sha.and_then(Data::as_str), Some("newer"));
}

#[test]
fn the_limit_is_for_all_the_searches_and_keeps_the_latest() {
    let (_user, mut ws) = drawn(r#"account_work { id = "pulls", limit = 2 }"#);
    let first = asked(&mut ws);
    let on = |number: i64, author: &str, day: i64| {
        let mut pull = pull(number, author, Some("me"));
        pull["updatedAt"] = format!("2026-12-{day}T09:00:00Z").into();
        pull
    };
    let mine = page(&[on(1, "me", 24), on(2, "me", 20)], None);
    answer(&mut ws, &first[0].0, 200, &mine);
    let review = page(&[on(3, "mina", 22), on(4, "mina", 19)], None);
    answer(&mut ws, &first[1].0, 200, &review);
    let props = text(&ws, INNER);
    for (title, there) in [
        ("Change 1", true),
        ("Change 2", false),
        ("Change 3", true),
        ("Change 4", false),
    ] {
        assert_eq!(props.contains(title), there, "{title}");
    }
}

#[test]
fn only_words_for_a_state_look_past_what_is_open() {
    for (search, open) in [
        ("is:draft", true),
        ("label:bug is:private", true),
        ("is:closed", false),
        ("label:bug -is:open", false),
        ("state:closed", false),
        ("merged:>2026-01-01", false),
    ] {
        let view = format!(r#"account_work {{ id = "pulls", search = "{search}" }}"#);
        let (_user, mut ws) = drawn(&view);
        let query = format!("{:?}", asked(&mut ws)[0].1);
        let added = query.contains("sort:updated-desc is:open");
        assert_eq!(added, open, "{search}");
    }
}

#[test]
fn another_request_is_read_at_once() {
    let (_user, mut ws) =
        drawn(r#"account_work { id = "pulls", show = app.shows and "issues" or "pulls" }"#);
    assert_eq!(asked(&mut ws).len(), 2);
    // There and back: each is asked for anew.
    for (shows, kind) in [(true, "is:issue"), (false, "is:pr"), (true, "is:issue")] {
        ws.set_host("shows", shows.into());
        let _ = text(&ws, INNER);
        let sent = format!("{:?}", asked(&mut ws));
        assert!(sent.contains(kind), "{kind}: {sent}");
    }
}

#[test]
fn more_than_a_page_is_asked_for_and_an_old_answer_dropped() {
    let (_user, mut ws) = drawn(r#"account_work { id = "pulls", repos = { "harbor/desk" } }"#);
    let first = asked(&mut ws);
    assert_eq!(first.len(), 1);
    let query = format!("{:?}", first[0].1);
    assert!(query.contains("repo:harbor/desk") && !query.contains("author:@me"));
    answer(
        &mut ws,
        &first[0].0,
        200,
        &page(&[pull(1, "me", None)], Some("next")),
    );
    let more = asked(&mut ws);
    assert_eq!(more.len(), 2, "how it stands, and the next page");
    ws.send(INNER, WORK, "refresh".into());
    assert_eq!(asked(&mut ws).len(), 1);
    for (id, _) in &more {
        answer(&mut ws, id, 200, &page(&[pull(9, "me", None)], None));
    }
    let props = text(&ws, INNER);
    assert!(props.contains("Change 1") && !props.contains("Change 9"));
}

#[test]
fn a_refused_reading_says_why() {
    let (_user, mut ws) = drawn(r#"account_work { id = "pulls", show = "issues" }"#);
    let first = asked(&mut ws);
    let told = Data::map([
        ("reply", first[0].0.clone()),
        ("ok", false.into()),
        ("error", "the user said no".into()),
    ]);
    ws.send("provider:accounts", WORK, told);
    assert!(text(&ws, INNER).contains("the user said no"));
}

fn shell(ws: &Workspace) -> Data {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.slot(SHELL).unwrap().state().unwrap().unwrap()
}

fn ask(ws: &mut Workspace, key: &str, text: &str) {
    let ask = json!({ "key": key, "title": "x", "text": text });
    ws.send("window-1", "topic:work/ask", map(&ask));
}

fn start(ws: &mut Workspace, chat: &str, window: i64, prompt: &str) {
    let seat = shell(ws).get("suggested").unwrap().get("seat").cloned();
    ws.send(
        SHELL,
        SHELL,
        Data::map([
            ("started", seat.unwrap()),
            ("chat", chat.into()),
            ("cwd", format!("/mods/window-{window}").as_str().into()),
            ("prompt", prompt.into()),
        ]),
    );
}

#[test]
fn simple_puts_an_item_in_a_new_chats_box_and_remembers_its_chat() {
    let (_dir, mut ws) = simple(&[]);
    let chats = |ws: &Workspace| format!("{:?}", ws.topic("work/chats"));
    // What the user would not see is taken out; nothing is sent.
    ask(
        &mut ws,
        "desk#1",
        "Fix the\u{200b} tests\nhttps://example.com",
    );
    let words = shell(&ws).get("suggested").cloned().unwrap();
    assert_eq!(
        words.get("text").and_then(Data::as_str),
        Some("Fix the tests\nhttps://example.com")
    );
    let sent = ws.take_outbox();
    assert!(
        !sent
            .iter()
            .any(|(to, _, msg)| to == "chat" && msg.get("prompt").is_some()),
        "{sent:?}"
    );
    start(
        &mut ws,
        "c1",
        5,
        "Fix the tests\nhttps://example.com, please",
    );
    assert!(chats(&ws).contains("desk#1") && chats(&ws).contains("c1"));
    // Asked again, it is the same chat.
    let before = shell(&ws).get("suggested").cloned();
    ws.send(SHELL, SHELL, "new".into());
    ask(&mut ws, "desk#1", "Fix the tests");
    assert_eq!(shell(&ws).get("suggested").cloned(), before);
    assert!(matches!(shell(&ws).get("current"), Some(current) if *current != Data::Nil));
    // Another prompt in its place is about something else.
    ask(&mut ws, "desk#2", "Review the change");
    start(&mut ws, "c2", 6, "What's the weather?");
    assert!(!chats(&ws).contains("desk#2"));
    ws.send(SHELL, SHELL, map(&json!({ "forget": "c1", "window": 5 })));
    assert!(!chats(&ws).contains("desk#1"));
}

/// A chat's record changes with every word its agent writes.
#[test]
fn only_a_change_of_how_a_chat_is_draws_the_list_again() {
    let (_user, mut ws) =
        drawn(&INVOICES.replacen("work_list {", r#"work_list { scope = "s","#, 1));
    ws.send(SHELL, "topic:work/chats", map(&json!({ "s:power": "c1" })));
    let mut said = |status: &str, words: &str| {
        let view = json!({ "status": status, "title": "Pay", "text": words });
        let chat = json!({ "chats": [{ "id": "c1", "view": view }] });
        let drawn = ws.set_host("chat", map(&chat));
        (drawn, text(&ws, LIST).contains("An agent is working on it"))
    };
    let (first, working) = said("working", "one");
    assert!(working && first > 2, "{first}");
    // The watch and what is in it, and not the list.
    assert_eq!(said("working", "one two"), (2, true));
    let (last, working) = said("idle", "one two");
    assert!(!working && last > 2, "{last}");
    // The chat is no longer the item's, and then no item has one.
    for gone in [json!({ "s:other": "c1" }), json!({})] {
        ws.send(SHELL, "topic:work/chats", map(&json!({ "s:power": "c1" })));
        let view = json!({ "status": "working", "title": "Pay" });
        ws.set_host(
            "chat",
            map(&json!({ "chats": [{ "id": "c1", "view": view }] })),
        );
        assert!(text(&ws, LIST).contains("An agent is working on it"));
        ws.send(SHELL, "topic:work/chats", map(&gone));
        assert!(!text(&ws, LIST).contains("An agent is working on it"));
    }
}
