//! Simple's `chats-window` (`apps/simple`): what it asks the `chat` and
//! `past` providers, what it shows of the answers, and what a click does.
use {super::*, crate::SHELL, serde_json::json};

const CHATS: &str = "window-1/chats-window#c";

fn open(props: &str) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        "return mod { view = function() return ui.mount \"window-1\" end }",
    );
    write(
        user.path(),
        "mods/window-1/main.luau",
        &format!(
            r#"local chats_window = use "chats-window"
return mod {{ view = function() return chats_window {{ id = "c"{props} }} end }}"#
        ),
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = [
        root.join("app"),
        root.join("examples/projects"),
        root.join("examples/plugins/past-chats"),
        root.join("apps/simple"),
        user.path().to_owned(),
    ];
    let mut ws = Workspace::open(crate::Roots::new(roots), false);
    share(&mut ws, 1);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (user, ws)
}

/// The provider's data, with a window kept to the list as Simple has it.
fn share(ws: &mut Workspace, revision: i64) {
    let history = Data::map([("revision", Data::Integer(revision))]);
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("chats", Data::List(Vec::new())),
            ("history", history),
            ("list_only_mods", Data::List(vec!["window-*".into()])),
        ]),
    );
}

/// What it asked `provider` that has `key`, in turn.
fn asked(ws: &mut Workspace, provider: &str, key: &str) -> Vec<Data> {
    let out = ws.take_outbox();
    out.into_iter()
        .filter(|(to, from, msg)| to == provider && from == CHATS && msg.get(key).is_some())
        .map(|(_, _, msg)| msg)
        .collect()
}

fn map(value: &serde_json::Value) -> Data {
    match value {
        serde_json::Value::Null => Data::Nil,
        serde_json::Value::Bool(value) => Data::Bool(*value),
        serde_json::Value::Number(value) => Data::Integer(value.as_i64().unwrap()),
        serde_json::Value::String(value) => value.as_str().into(),
        serde_json::Value::Array(values) => Data::List(values.iter().map(map).collect()),
        serde_json::Value::Object(fields) => Data::map(
            fields
                .iter()
                .map(|(key, value)| (key.as_str(), map(value)))
                .collect::<Vec<_>>(),
        ),
    }
}

/// The number of its last question.
fn seq(ws: &Workspace) -> i64 {
    number(ws, "seq")
}

/// The same for Simple's own chats.
fn turn(ws: &Workspace) -> i64 {
    number(ws, "turn")
}

fn number(ws: &Workspace, field: &str) -> i64 {
    let state = ws.slot(CHATS).unwrap().state().unwrap().unwrap();
    state.get(field).and_then(Data::as_f64).unwrap() as i64
}

fn say(ws: &mut Workspace, provider: &str, answer: &serde_json::Value) {
    ws.send(&format!("provider:{provider}"), CHATS, map(answer));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// Two chats of Simple's, and two of other apps' found so far.
fn answer(ws: &mut Workspace, done: bool) {
    let seq = seq(ws);
    let own = json!({ "ok": true, "action": "history", "reply": format!("own:{}", turn(ws)),
        "today": "2026-12-24", "rows": [
        { "chat": "b", "title": "Fix the build", "cwd": "/mods/window-12", "messages": 4,
          "at": "2026-12-24T14:20:00", "updated": 40 },
        { "chat": "a", "title": "A trip to Lisbon", "cwd": "/mods/window-3", "messages": 8,
          "folder_name": "Travel", "at": "2026-12-23T09:05:00", "updated": 20 },
    ] });
    say(ws, "chat", &own);
    let others = json!({ "ok": true, "action": "find", "reply": format!("others:{seq}"),
        "today": "2026-12-24", "looked": 5, "total": 10, "done": done,
        "reached": "2026-12-22T00:00:00", "rows": [
        { "app": "claude", "name": "Claude Code", "session": "s-1", "project": "shop",
          "title": "The login redirect", "at": "2026-12-23T18:00:00", "updated": 30 },
        { "app": "codex", "name": "Codex", "session": "s-2", "project": "api", "gone": true,
          "title": "Page the orders", "at": "2026-12-22T08:00:00", "updated": 10 },
    ] });
    say(ws, "past", &others);
}

fn told(ws: &mut Workspace, message: serde_json::Value) {
    ws.send(CHATS, CHATS, map(&message));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn shown(ws: &Workspace) -> String {
    let tree = ws.view_tree(CHATS, &|_| true, &|_, _| None).unwrap();
    tree.lines()
}

/// All it draws: a row's own words too, which a screen reader hears as one.
fn drawn(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(CHATS).unwrap().view().unwrap())
}

/// The chats that are listed, in the list's order.
fn listed(ws: &Workspace) -> Vec<&'static str> {
    let shown = shown(ws);
    let mut found: Vec<(usize, &str)> = [
        "Fix the build",
        "A trip to Lisbon",
        "The login redirect",
        "Page the orders",
    ]
    .into_iter()
    .filter_map(|title| Some((shown.find(title)?, title)))
    .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, title)| title).collect()
}

#[test]
fn every_apps_chats_are_one_list_newest_first() {
    let (_user, mut ws) = open("");
    let out = asked(&mut ws, "past", "find");
    assert_eq!(
        out.last().unwrap().get("days").and_then(Data::as_f64),
        Some(7.0)
    );
    answer(&mut ws, false);
    assert_eq!(listed(&ws), [
        "Fix the build",
        "The login redirect",
        "A trip to Lisbon",
        "Page the orders"
    ]);
    let text = drawn(&ws);
    for part in [
        "Looking for your chats",
        "50%",
        "4 chats so far",
        "Claude Code",
        "shop",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(
        text.contains("Thu 24") && text.contains("We 18:00"),
        "{text}"
    );
    // Days, an app, a project: each narrows what is there, asking for nothing.
    ws.take_outbox();
    told(&mut ws, json!({ "bar": "2026-12-23" }));
    assert_eq!(listed(&ws), ["The login redirect", "A trip to Lisbon"]);
    told(&mut ws, json!({ "only": "claude" }));
    assert_eq!(listed(&ws), ["The login redirect"]);
    told(&mut ws, json!("clear"));
    told(&mut ws, json!({ "field": "project", "value": "API" }));
    assert_eq!(listed(&ws), ["Page the orders"]);
    told(&mut ws, json!({ "field": "project", "value": "" }));
    told(&mut ws, json!("side"));
    assert!(shown(&ws).contains("What was said"));
    told(&mut ws, json!({ "tick": "simple" }));
    told(&mut ws, json!({ "field": "title", "value": "the" }));
    assert_eq!(listed(&ws), ["The login redirect", "Page the orders"]);
    assert!(asked(&mut ws, "past", "find").is_empty());
    // Nothing of a chat, nor what is looked for, is in what the app saves.
    let state = format!("{:?}", ws.slot(CHATS).unwrap().state().unwrap().unwrap());
    assert!(
        !state.contains("Lisbon") && !state.contains("login"),
        "{state}"
    );
}

#[test]
fn words_are_searched_everywhere_and_a_later_question_wins() {
    let (_user, mut ws) = open(", days = 0");
    answer(&mut ws, true);
    ws.take_outbox();
    // One letter is in every chat.
    told(&mut ws, json!({ "field": "words", "value": "r" }));
    assert!(asked(&mut ws, "past", "find").is_empty());
    told(&mut ws, json!({ "field": "words", "value": "redirect" }));
    let before = seq(&ws);
    let out = ws.take_outbox();
    let has = |provider: &str, key: &str| {
        let mut to = out.iter().filter(|(to, ..)| to == provider);
        to.any(|(_, _, msg)| msg.get(key) == Some(&"redirect".into()))
    };
    assert!(has("past", "words") && has("chat", "search"));
    // What was there stays until the first answer.
    assert_eq!(listed(&ws).len(), 4);
    let hit = json!({ "ok": true, "action": "find", "reply": format!("others:{before}"),
        "today": "2026-12-24", "looked": 1, "total": 10, "done": false,
        "reached": "2026-11-03T00:00:00", "rows": [
        { "app": "claude", "name": "Claude Code", "session": "s-1", "project": "shop",
          "title": "The login redirect", "at": "2026-12-23T18:00:00", "updated": 30,
          "before": "it ", "found": "redirects", "after": " twice" },
    ] });
    say(&mut ws, "past", &hit);
    assert_eq!(listed(&ws), ["The login redirect"]);
    let text = drawn(&ws);
    assert!(
        text.contains("Searching what was said") && text.contains("it redirects twice"),
        "{text}"
    );
    // Stopped, it says so to the provider; other words drop a late answer.
    told(&mut ws, json!("stop"));
    assert_eq!(asked(&mut ws, "past", "stop").len(), 1);
    say(&mut ws, "past", &json!("past-changed"));
    assert!(asked(&mut ws, "past", "find").is_empty());
    told(&mut ws, json!({ "field": "words", "value": "redirects" }));
    say(
        &mut ws,
        "past",
        &json!({ "ok": true, "reply": format!("others:{before}"), "rows": [],
        "looked": 9, "total": 10, "done": true }),
    );
    assert_eq!(listed(&ws), ["The login redirect"]);
}

/// A page of Simple's own chats, numbered from `first`.
fn own_page(ws: &mut Workspace, key: &str, first: usize, count: usize, next: Option<&str>) {
    page_after_deletions(ws, key, first, count, next, 0);
}

fn page_after_deletions(
    ws: &mut Workspace,
    key: &str,
    first: usize,
    count: usize,
    next: Option<&str>,
    deletions: usize,
) {
    let rows: Vec<_> = (first..first + count)
        .map(|n| {
            json!({ "chat": format!("c{n}"), "title": format!("Own {n}."), "cwd": "/",
                "at": "2026-12-24T14:20:00", "updated": 9000 - n })
        })
        .collect();
    let answer = json!({ "ok": true, "reply": format!("own:{}", turn(ws)), key: rows,
        "today": "2026-12-24", "next": next, "deletions": deletions });
    say(ws, "chat", &answer);
}

#[test]
fn every_page_of_simples_own_chats_is_listed() {
    let (_user, mut ws) = open("");
    ws.take_outbox();
    let has = |ws: &Workspace, count: &str| shown(ws).contains(count);
    own_page(&mut ws, "rows", 0, 2, Some("p2"));
    let more = asked(&mut ws, "chat", "after");
    assert_eq!(more[0].get("after"), Some(&"p2".into()));
    assert_eq!(more[0].get("days").and_then(Data::as_f64), Some(7.0));
    own_page(&mut ws, "rows", 2, 2, None);
    assert!(ws.take_outbox().is_empty());
    assert!(has(&ws, "4 chats"), "{}", shown(&ws));
    // One went on: only the newest are asked for again, the rest stay.
    share(&mut ws, 2);
    assert_eq!(asked(&mut ws, "chat", "history").len(), 1);
    own_page(&mut ws, "rows", 0, 2, Some("p2"));
    assert!(ws.take_outbox().is_empty());
    assert!(has(&ws, "4 chats"), "{}", shown(&ws));
    // All of them in one page: what is not in it is gone.
    share(&mut ws, 3);
    own_page(&mut ws, "rows", 0, 3, None);
    assert!(has(&ws, "3 chats"), "{}", shown(&ws));
    // A search is of the same days, and goes on to its end too.
    ws.take_outbox();
    told(&mut ws, json!({ "field": "words", "value": "redirect" }));
    let search = asked(&mut ws, "chat", "search");
    assert_eq!(search[0].get("days").and_then(Data::as_f64), Some(7.0));
    own_page(&mut ws, "hits", 0, 2, Some("p2"));
    let more = asked(&mut ws, "chat", "after");
    assert_eq!(more[0].get("search"), Some(&"redirect".into()));
    // One goes on before its last page came: that is asked for after.
    share(&mut ws, 4);
    ws.take_outbox();
    own_page(&mut ws, "hits", 0, 2, Some("p2"));
    let more = asked(&mut ws, "chat", "after");
    assert_eq!(more[0].get("after"), Some(&"p2".into()));
    own_page(&mut ws, "hits", 2, 1, None);
    assert!(has(&ws, "3 chats"), "{}", shown(&ws));
}

#[test]
fn a_deletion_refreshes_even_a_finished_second_page() {
    let (_user, mut ws) = open("");
    own_page(&mut ws, "rows", 0, 2, Some("old"));
    own_page(&mut ws, "rows", 2, 2, None);
    assert!(shown(&ws).contains("4 chats"));
    ws.take_outbox();

    // The deletion and a later update can reach the window together.
    share(&mut ws, 3);
    assert_eq!(asked(&mut ws, "chat", "history").len(), 1);
    page_after_deletions(&mut ws, "rows", 0, 2, Some("fresh"), 1);
    let more = asked(&mut ws, "chat", "after");
    assert_eq!(more.len(), 1);
    assert_eq!(more[0].get("after"), Some(&"fresh".into()));
    page_after_deletions(&mut ws, "rows", 2, 1, None, 1);
    let text = shown(&ws);
    assert!(
        text.contains("3 chats") && !text.contains("Own 3."),
        "{text}"
    );
}

#[test]
fn a_deletion_during_a_search_restarts_with_a_fresh_cursor() {
    let (_user, mut ws) = open(r#", words = "redirect""#);
    own_page(&mut ws, "hits", 0, 2, Some("old"));
    ws.take_outbox();
    page_after_deletions(&mut ws, "hits", 2, 1, None, 1);
    let again = asked(&mut ws, "chat", "search");
    assert_eq!(again.len(), 1);
    assert!(again[0].get("after").is_none());
    page_after_deletions(&mut ws, "hits", 1, 2, None, 1);
    assert!(shown(&ws).contains("2 chats"));
}

/// The first page then has what was the first chat of the second.
#[test]
fn a_chat_deleted_between_two_pages_repeats_no_other() {
    let (_user, mut ws) = open("");
    own_page(&mut ws, "rows", 0, 3, Some("p2"));
    ws.take_outbox();
    share(&mut ws, 2);
    assert_eq!(asked(&mut ws, "chat", "history").len(), 1);
    // "c0" is gone, so "c3" comes in this page, and in the next one again.
    own_page(&mut ws, "rows", 1, 3, Some("p2 now"));
    let more = asked(&mut ws, "chat", "after");
    assert_eq!(more[0].get("after"), Some(&"p2".into()));
    own_page(&mut ws, "rows", 3, 2, None);
    let text = shown(&ws);
    assert!(
        text.contains("4 chats") && !text.contains("Own 0."),
        "{text}"
    );
    assert_eq!(
        text.matches("Own 3.").count(),
        text.matches("Own 4.").count(),
        "{text}"
    );
}

/// A component has little memory, and a user may have any number of chats.
#[test]
fn as_many_chats_are_held_as_there_is_room_for() {
    let said = "\u{767b}\u{9332}".repeat(40);
    for (title, said) in [("Plan a trip", None), (&*said, Some(&said))] {
        let (_user, mut ws) = open(", days = 0");
        let row = |n: usize| {
            let mut row = json!({ "title": format!("{title} {n}"), "at": format!("2026-12-23T{:08}", 90_000_000 - n),
                "updated": 90_000_000 - n });
            if let Some(said) = said {
                row["before"] = json!(format!("{said}{n}"));
                row["found"] = json!("redirect");
                row["after"] = json!(format!("{n}{said}{said}"));
            }
            row
        };
        ws.take_outbox();
        let (mut own, mut others, mut stopped) = (0, 0, false);
        let mut asks = true;
        while asks || !stopped {
            assert!(own + others < 20_000, "it never says it has enough");
            if asks {
                let rows: Vec<_> = (own..own + 200)
                    .map(|n| {
                        let mut row = row(2 * n);
                        row["chat"] = json!(format!("1766543{n:06}"));
                        row["cwd"] =
                            json!("/Users/someone/Library/Application Support/mods/window-12");
                        row["reply"] = json!("What the last answer said.");
                        row
                    })
                    .collect();
                own += 200;
                let answer = json!({ "ok": true, "reply": format!("own:{}", turn(&ws)),
                    "rows": rows, "today": "2026-12-24", "next": "more" });
                say(&mut ws, "chat", &answer);
                asks = !asked(&mut ws, "chat", "after").is_empty();
            }
            if !stopped {
                let rows: Vec<_> = (others..others + 200)
                    .map(|n| {
                        let mut row = row(2 * n + 1);
                        row["app"] = json!("claude");
                        row["name"] = json!("Claude Code");
                        row["project"] = json!("shop");
                        row["session"] = json!(format!("0b9d2f7e-6d0c-4a51-9f6e-{n:012}"));
                        row
                    })
                    .collect();
                others += 200;
                let answer = json!({ "ok": true, "action": "find", "reply": format!("others:{}", seq(&ws)),
                    "rows": rows, "today": "2026-12-24", "looked": 1, "total": 2, "done": false,
                    "reached_at": 90_000_000 - (2 * others - 1) });
                say(&mut ws, "past", &answer);
                stopped = !asked(&mut ws, "past", "stop").is_empty();
            }
        }
        let text = shown(&ws);
        assert!(text.contains("Only the newest are here"), "{text}");
        // External chats disappear. A partial Simple page was cut, so its
        // cursor would skip rows. Refetch from the beginning just once.
        say(&mut ws, "past", &json!("past-changed"));
        assert_eq!(asked(&mut ws, "past", "find").len(), 1);
        let empty = json!({"ok":true,"reply":format!("others:{}",seq(&ws)),
            "action":"find","done":true,"looked":0,"total":0,"rows":[]});
        say(&mut ws, "past", &empty);
        let refill = asked(&mut ws, "chat", "history");
        assert_eq!(refill.len(), 1);
        assert!(refill[0].get("after").is_none());
        own_page(&mut ws, "rows", 0, 200, Some("more"));
        assert_eq!(asked(&mut ws, "chat", "after").len(), 1);
        // It goes on working: filters, and chats that go on.
        for again in 2..12 {
            told(&mut ws, json!({ "field": "project", "value": "sh" }));
            told(&mut ws, json!({ "field": "project", "value": "" }));
            share(&mut ws, again);
            own_page(&mut ws, "rows", 0, 200, Some("more"));
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        }
    }
}

/// A search may find nothing in other apps' chats while Simple's own fill the
/// window: it ends once it gets to chats there is no room for.
#[test]
fn a_search_that_finds_nothing_ends_when_the_window_is_full() {
    let (_user, mut ws) = open(", days = 0");
    let nothing = |ws: &mut Workspace, reached_at: usize| {
        let answer = json!({ "ok": true, "action": "find", "reply": format!("others:{}", seq(ws)),
            "rows": [], "today": "2026-12-24", "looked": 1, "total": 2, "done": false,
            "reached_at": reached_at });
        say(ws, "past", &answer);
        !asked(ws, "past", "stop").is_empty()
    };
    let mut own = 0;
    let mut asks = true;
    while asks {
        assert!(own < 20_000, "it never says it has enough");
        assert!(!nothing(&mut ws, 1), "there is room for older ones");
        let rows: Vec<_> = (own..own + 200)
            .map(|n| {
                json!({ "chat": format!("c{n}"), "title": format!("Plan a trip {n}"), "cwd": "/",
                    "at": "2026-12-23T09:00:00", "updated": 90_000_000 - n })
            })
            .collect();
        own += 200;
        let answer = json!({ "ok": true, "reply": format!("own:{}", turn(&ws)),
            "rows": rows, "today": "2026-12-24", "next": "more" });
        say(&mut ws, "chat", &answer);
        asks = !asked(&mut ws, "chat", "after").is_empty();
    }
    assert!(!nothing(&mut ws, 90_000_000), "newer ones may still come");
    assert!(nothing(&mut ws, 1));
}

#[test]
fn a_chat_is_read_beside_the_list_and_gone_on_with() {
    let (_user, mut ws) = open("");
    answer(&mut ws, true);
    ws.take_outbox();
    told(&mut ws, json!({ "open": "claude:s-1" }));
    let read = asked(&mut ws, "past", "read");
    let one = read[0].get("read").unwrap();
    assert_eq!(one.get("session"), Some(&"s-1".into()));
    let page = json!({ "ok": true, "action": "read", "reply": read[0].get("id").unwrap().as_str(),
        "first": 40, "count": 90, "messages": [
        { "user": true, "text": "It loops.", "marks": [[4, 8]] },
        { "user": false, "text": "**Fixed.**" },
    ] });
    say(&mut ws, "past", &page);
    let text = shown(&ws);
    for part in [
        "It loops.",
        "Fixed.",
        "90 messages",
        "Earlier Messages",
        "Later Messages",
        "Carry On Here",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    told(&mut ws, json!("go-on"));
    let on = asked(&mut ws, "past", "carry_on");
    assert_eq!(
        on[0].get("carry_on").unwrap().get("app"),
        Some(&"claude".into())
    );
    // Down the list, and one whose folder went away can only be read.
    told(&mut ws, json!("down"));
    told(&mut ws, json!("down"));
    assert!(shown(&ws).contains("Its folder is gone"));
    // Simple's own opens where it is.
    ws.take_outbox();
    told(&mut ws, json!({ "open": "simple:a" }));
    assert_eq!(asked(&mut ws, "chat", "read_chat").len(), 1);
    told(&mut ws, json!("go-on"));
    let state = ws.slot(CHATS).unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("shell").and_then(Data::as_f64), Some(1.0));
    told(&mut ws, json!("escape"));
    assert!(!shown(&ws).contains("Open Chat"));
    // The window around it, which an agent wrote, can't press the button.
    told(&mut ws, json!({ "open": "claude:s-1" }));
    ws.take_outbox();
    ws.send("window-1", CHATS, "go-on".into());
    assert!(asked(&mut ws, "past", "carry_on").is_empty());
    let problems = ws.problems();
    assert!(
        problems
            .iter()
            .any(|(who, error)| *who == "window-1" && error.to_string().contains("guarded")),
        "{problems:?}"
    );
}

#[test]
fn it_asks_for_simples_again_when_a_chat_went_on_and_for_all_on_other_days() {
    let (_user, mut ws) = open(r#", from = "2026-12-01", to = "2026-12-24""#);
    let first = asked(&mut ws, "chat", "history");
    assert_eq!(first[0].get("from"), Some(&"2026-12-01".into()));
    assert_eq!(first[0].get("days"), None);
    answer(&mut ws, true);
    ws.take_outbox();
    share(&mut ws, 1);
    assert!(ws.take_outbox().is_empty());
    share(&mut ws, 2);
    let again = ws.take_outbox();
    let to: Vec<&str> = again.iter().map(|(to, ..)| to.as_str()).collect();
    assert_eq!(to, ["chat"]);
    told(&mut ws, json!({ "select": "30" }));
    assert_eq!(asked(&mut ws, "past", "find").len(), 1);
    // A date typed in the sidebar, and one that is none.
    told(&mut ws, json!({ "field": "from", "value": "2026-2-30" }));
    assert!(ws.take_outbox().is_empty());
    told(&mut ws, json!({ "field": "from", "value": "2026-2-3" }));
    let find = asked(&mut ws, "past", "find");
    assert_eq!(find[0].get("from"), Some(&"2026-02-03".into()));
}

#[test]
fn only_the_messages_of_rows_in_sight_are_counted_once() {
    let (_user, mut ws) = open("");
    answer(&mut ws, true);
    ws.take_outbox();
    let sight = json!({ "msg": "rows", "first": 1, "last": 3 });
    told(&mut ws, sight.clone());
    let count = asked(&mut ws, "past", "count");
    assert_eq!(
        count[0].get("count"),
        Some(&Data::List(vec!["claude:s-1".into()]))
    );
    told(&mut ws, sight);
    assert!(asked(&mut ws, "past", "count").is_empty());
    say(
        &mut ws,
        "past",
        &json!({ "ok": true, "action": "count", "reply": "count",
        "counts": { "claude:s-1": 86 } }),
    );
    assert!(drawn(&ws).contains("\"86\""));
}

/// What a part of an answer, a filter and a letter typed cost with 2,600
/// chats listed, each drawn too:
/// `cargo test --release -p moonframe-core chats_window_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn chats_window_cost() {
    let (_user, mut ws) = open(", days = 0");
    let mut timed = |name: &str, provider: Option<&str>, message: &serde_json::Value| {
        let message = map(message);
        let from = provider.map_or_else(|| CHATS.to_owned(), |name| format!("provider:{name}"));
        let started = std::time::Instant::now();
        ws.send(&from, CHATS, message);
        println!("{name}: {:?}", started.elapsed());
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        seq(&ws)
    };
    let seq = timed("first", None, &json!("escape"));
    for part in 0..13 {
        let rows: Vec<_> = (0..200)
            .map(|row| {
                let at = part * 200 + row;
                json!({ "app": "claude", "name": "Claude Code", "session": format!("s-{at}"),
                    "project": "shop", "title": format!("The login redirect {at}"),
                    "at": format!("2026-{:02}-23T18:00:00", 12 - at / 220), "updated": 5000 - at })
            })
            .collect();
        let answer = json!({ "ok": true, "action": "find", "reply": format!("others:{seq}"),
            "today": "2026-12-24", "looked": 1, "total": 2, "done": part == 12, "rows": rows });
        timed("200 more", Some("past"), &answer);
    }
    timed("a month", None, &json!({ "bar": "2026-12" }));
    timed(
        "a project",
        None,
        &json!({ "field": "project", "value": "sh" }),
    );
    timed("the sidebar", None, &json!("side"));
}

/// In Simple itself, whose shell obeys no window but on its topic.
#[test]
fn a_click_shows_the_chat_in_simple() {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "mods/window-1/main.luau",
        r#"local chats_window = use "chats-window"
return mod { tab = { title = "Chats" }, view = function() return chats_window { id = "c" } end }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = crate::AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = vec![
        root.join("examples/projects"),
        root.join("examples/plugins/past-chats"),
    ];
    let roots = crate::Roots::profile(
        root.join("app"),
        packages,
        Some(app),
        None,
        user.path().to_owned(),
    );
    let mut ws = Workspace::open(roots, false);
    share(&mut ws, 1);
    ws.set_window(crate::WindowState {
        size: Some((1200, 700)),
        ..crate::WindowState::default()
    });
    let shell = SHELL;
    let (to, msg) = ws
        .agent_command(shell, "show_chat", Some("1:z"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    let mut out = ws.take_outbox();
    out.retain(|(to, _, msg)| to == "chat" && msg.get("history") == Some(&"recent".into()));
    let (_, chats, request) = out.pop().unwrap();
    assert!(chats.contains("chats-window#c"), "{chats}");
    let id = request.get("id").unwrap().as_str();
    let answer = json!({ "ok": true, "action": "history", "reply": id, "rows": [
        { "chat": "a", "title": "A trip to Lisbon", "cwd": "/mods/window-3", "updated": 1,
          "at": "2026-12-23T09:05:00" },
    ] });
    ws.send("provider:chat", &chats, map(&answer));
    ws.send(&chats, &chats, map(&json!({ "open": "simple:a" })));
    ws.send(&chats, &chats, "go-on".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let opened = ws.take_outbox().into_iter().any(|(to, from, msg)| {
        to == "chat" && from == shell && msg.get("open_past") == Some(&"a".into())
    });
    assert!(opened, "the shell loads the chat");
    let state = ws.slot(shell).unwrap().state().unwrap().unwrap();
    assert!(format!("{state:?}").contains("Lisbon"), "with its title");

    // Another app's, which its provider asks the shell to go on with.
    let past =
        json!({ "carry_on": { "app": "codex", "session": "s", "cwd": "/api", "title": "Orders" } });
    ws.send("provider:past", shell, map(&past));
    let out = ws.take_outbox();
    let (_, _, start) = out
        .iter()
        .find(|(_, _, msg)| msg.get("start").is_some())
        .unwrap();
    assert_eq!(
        (start.get("load"), start.get("cwd")),
        (Some(&"s".into()), Some(&"/api".into()))
    );
    let started = json!({ "ok": true, "action": "start", "reply": "Orders", "chat": "n" });
    ws.send("provider:chat", shell, map(&started));
    let title = ws
        .view_tree(shell, &|_| true, &|_, _| None)
        .unwrap()
        .lines();
    assert!(title.contains("Orders"), "{title}");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_project_selected_while_history_loads_filters_the_first_results() {
    let (_user, mut ws) = open(", days = 0");
    let initial = shown(&ws);
    assert!(
        initial.contains("Search what was said") && initial.contains("Any project"),
        "{initial}"
    );
    told(&mut ws, json!({"field":"project","value":"shop"}));
    assert!(shown(&ws).contains("shop"));
    answer(&mut ws, true);
    assert_eq!(listed(&ws), ["The login redirect"]);
}

#[test]
fn a_private_notification_refreshes_the_current_filter_once() {
    let (_dir, mut ws) = open(", days = 30");
    ws.take_outbox();
    let initial = seq(&ws);
    let own = turn(&ws);
    for _ in 0..3 {
        say(&mut ws, "past", &json!("past-changed"));
        assert_eq!(seq(&ws), initial);
    }
    answer(&mut ws, true);
    assert_eq!(turn(&ws), own);
    let finds = asked(&mut ws, "past", "find");
    assert_eq!(finds.len(), 1);
    assert_eq!(finds[0].get("days"), Some(&Data::Integer(30)));
    assert_eq!(finds[0].get("watch"), Some(&Data::Bool(true)));
    let refresh = seq(&ws);
    say(
        &mut ws,
        "past",
        &json!({"reply":format!("others:{refresh}"), "action":"find", "ok":true, "rows":[], "done":true}),
    );
    assert_eq!(listed(&ws), ["Fix the build", "A trip to Lisbon"]);
    ws.set_host("past", map(&json!({ "elsewhere": 2 })));
    assert!(asked(&mut ws, "past", "find").is_empty());
}
