//! `listing`: from a provider that searches, as Simple's msgvault does, with
//! its card in a chat; from `items`; and filled by `account-mail`.
use {
    super::*,
    crate::{AppLayer, Roots, SHELL},
};

const WINDOW: &str = "shell/listing#mail";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A shell that draws `view`, a component of the app's.
fn drawn(view: &str) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        &format!(
            r#"local listing, account_mail = use "listing", use "account-mail"
return mod {{
    init = function(previous) return previous or {{ heard = {{}} }} end,
    update = function(state, msg) table.insert(state.heard, msg) end,
    view = function(_, app) return {view} end,
}}"#
        ),
    );
    let roots = [root().join("app"), user.path().to_owned()];
    let ws = Workspace::open(Roots::new(roots), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (user, ws)
}

fn window() -> (tempfile::TempDir, Workspace) {
    drawn(r#"listing { id = "mail", source = "provider:msgvault" }"#)
}

/// What the provider was sent, with who asked.
fn asked(ws: &mut Workspace) -> Vec<(String, Data)> {
    let mut out = ws.take_outbox();
    out.retain(|(to, ..)| to == "msgvault");
    out.into_iter().map(|(_, from, msg)| (from, msg)).collect()
}

fn hear(ws: &mut Workspace, to: &str, msg: Data) {
    ws.send("provider:msgvault", to, msg);
}

fn text(ws: &Workspace, slot: &str) -> String {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    format!("{:?}", ws.slot(slot).unwrap().view().unwrap())
}

/// Whether an empty list has its button and its `r` key.
fn offers_refresh(view: &str) -> bool {
    view.contains("\"Refresh\"") && view.contains("\"refresh\"")
}

fn row(id: i64, from: &str, subject: &str, day: &str) -> Data {
    Data::map([
        ("id", Data::Integer(id)),
        ("from", from.into()),
        ("subject", subject.into()),
        ("text", "It fits!".into()),
        ("sent", format!("{day}T10:00:00Z").as_str().into()),
        ("year", Data::Integer(day[..4].parse().unwrap())),
        ("day", day.into()),
        ("date", day[2..].into()),
        ("size", "84k".into()),
        ("files", (id == 1).into()),
    ])
}

fn search(text: &str, state: &str, found: i64) -> Data {
    Data::map([
        ("text", text.into()),
        ("state", state.into()),
        ("found", Data::Integer(found)),
        ("read", Data::Integer(2)),
        ("years", Data::Integer(4)),
        ("reading", Data::Integer(2024)),
    ])
}

/// Two searches: the first found both messages, the second still runs.
fn mail(look: &str) -> Data {
    let hit = |query: i64, id: i64| Data::List(vec![Data::Integer(query), Data::Integer(id)]);
    let fields = [
        ("state", "ready".into()),
        ("afresh", true.into()),
        ("look", look.into()),
        ("beside", false.into()),
        ("first", Data::Integer(2023)),
        ("last", Data::Integer(2026)),
        (
            "searches",
            Data::List(vec![
                search("lave-linge", "done", 2),
                search("darty", "running", 1),
            ]),
        ),
        (
            "rows",
            Data::List(vec![
                row(2, "Leo Martin", "Re: laundry", "2026-02-03"),
                row(1, "Darty", "Votre facture", "2025-03-14"),
            ]),
        ),
        ("hits", Data::List(vec![hit(1, 2), hit(1, 1), hit(2, 1)])),
    ];
    Data::map([("listing", Data::map(fields))])
}

#[test]
fn both_looks_show_the_searches_and_what_they_found() {
    for look in ["comfortable", "console"] {
        let (_user, mut ws) = window();
        assert_eq!(asked(&mut ws), [(
            WINDOW.to_owned(),
            Data::map([("watch", true.into())])
        )]);
        hear(&mut ws, WINDOW, mail(look));
        let view = text(&ws, WINDOW);
        for shown in ["Reading 2024", "2 of 4 years", "lave-linge", "darty"] {
            assert!(view.contains(shown), "{look}: {shown}");
        }
        assert_eq!(view.contains("MSGVAULT"), look == "console");
        ws.send(WINDOW, WINDOW, "look".into());
        let other = if look == "console" {
            "comfortable"
        } else {
            "console"
        };
        assert_eq!(asked(&mut ws)[0].1, Data::map([("look", other.into())]));
        ws.send(WINDOW, WINDOW, "stop".into());
        assert_eq!(asked(&mut ws)[0].1, Data::map([("stop", true.into())]));
    }
}

#[test]
fn a_message_opens_and_its_files_are_asked_for_by_place() {
    for look in ["comfortable", "console"] {
        opens(look);
    }
}

fn opens(look: &str) {
    let (_user, mut ws) = window();
    hear(&mut ws, WINDOW, mail(look));
    asked(&mut ws);
    // The second search found only one of the two, which the keys then move to.
    ws.send(WINDOW, WINDOW, Data::map([("query", Data::Integer(2))]));
    ws.send(WINDOW, WINDOW, "enter".into());
    ws.send(WINDOW, WINDOW, "enter".into());
    assert_eq!(asked(&mut ws)[0].1, Data::map([("open", Data::Integer(1))]));
    let file = |name: &str, opens: bool| {
        Data::map([
            ("name", name.into()),
            ("size", "84k".into()),
            ("opens", opens.into()),
        ])
    };
    let message = Data::map([
        ("id", Data::Integer(1)),
        ("subject", "Votre facture".into()),
        ("from", "Darty".into()),
        ("to", "You".into()),
        ("cc", "".into()),
        ("date", "Fri 14 Mar 2025".into()),
        ("text", "Merci pour votre achat.".into()),
        ("cut", false.into()),
        (
            "files",
            Data::List(vec![file("a.zip", false), file("b.pdf", true)]),
        ),
    ]);
    hear(&mut ws, WINDOW, Data::map([("message", message)]));
    let view = text(&ws, WINDOW);
    for shown in ["Merci pour votre achat.", "a.zip", "b.pdf"] {
        assert!(view.contains(shown), "{look}: {shown}");
    }
    // One that does not open is only saved.
    ws.send(WINDOW, WINDOW, "first-show".into());
    assert!(asked(&mut ws).is_empty());
    for (act, place) in [("save", 1), ("show", 2)] {
        ws.send(WINDOW, WINDOW, Data::map([(act, Data::Integer(place))]));
        let file = Data::map([("id", Data::Integer(1)), ("file", Data::Integer(place))]);
        assert_eq!(asked(&mut ws)[0].1, Data::map([(act, file)]));
    }
    // Nothing of the mail is in the state, which is kept on disk.
    let state = format!("{:?}", ws.slot(WINDOW).unwrap().state().unwrap());
    assert!(
        !state.contains("facture") && !state.contains("Merci"),
        "{state}"
    );
}

#[test]
fn it_says_why_there_is_no_list() {
    let (_user, mut ws) = window();
    for (state, says) in [
        ("empty", "Nothing searched yet"),
        ("asking", "May the agent"),
        ("off", "Turn it on in Settings"),
        ("unavailable", "Nothing to show"),
    ] {
        let told = Data::map([("state", state.into()), ("afresh", true.into())]);
        hear(&mut ws, WINDOW, Data::map([("listing", told)]));
        let view = text(&ws, WINDOW);
        assert!(view.contains(says) && !offers_refresh(&view), "{state}");
    }
}

/// Simple itself, with one chat whose agent called `tool`.
fn simple(tool: &str) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let app = AppLayer {
        path: root().join("apps/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root().join("app"),
        [root().join("examples/projects")],
        Some(app),
        None,
        user.path().to_owned(),
    );
    let mut ws = Workspace::open(roots, false);
    let item = Data::map([
        ("type", "tool".into()),
        ("id", "t1".into()),
        ("kind", "other".into()),
        ("title", tool.into()),
        ("status", "done".into()),
    ]);
    let group = Data::map([
        ("type", "tools".into()),
        ("key", "g1".into()),
        ("title", "Searched".into()),
        ("status", "done".into()),
        ("items", Data::List(vec![item])),
    ]);
    let view = Data::map([
        ("status", "idle".into()),
        ("accepts", true.into()),
        ("rows", Data::List(vec![group])),
    ]);
    let chat = Data::map([
        ("id", "c1".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-7".into()),
        ("status", "live".into()),
        ("view", view),
    ]);
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("cwd", "/mods".into()),
        ("chats", Data::List(vec![chat])),
    ]);
    ws.set_host("chat", service);
    ws.set_host("msgvault", Data::map([("available", true.into())]));
    ws.take_outbox();
    ws.send(
        SHELL,
        SHELL,
        Data::map([
            ("started", Data::Integer(1)),
            ("chat", "c1".into()),
            ("cwd", "/mods/window-7".into()),
            ("prompt", "Find it".into()),
        ]),
    );
    (user, ws)
}

#[test]
fn a_chat_shows_its_search_and_opens_it_in_its_window() {
    let (_user, mut ws) = simple("mcp__moonframe-msgvault__mail_search");
    let sent = asked(&mut ws);
    let board = |more: (&str, Data)| Data::map([("board", "window-7".into()), more]);
    // Whatever the number had before is another chat's.
    assert!(sent.contains(&(SHELL.to_owned(), Data::map([("revoke", "window-7".into())]))));
    let watch = board(("watch", true.into()));
    let card = sent
        .iter()
        .find(|(_, msg)| *msg == watch)
        .unwrap()
        .0
        .clone();
    assert_eq!(crate::agent_mod(&card), SHELL, "{card}");
    hear(&mut ws, &card, mail("comfortable"));
    assert!(text(&ws, &card).contains("Show all 2"));
    ws.send(&card, &card, "all".into());
    assert_eq!(asked(&mut ws)[0].1, board(("window", true.into())));
    // One the agent uses for something else says so.
    let made = Data::map([
        ("window", "window-7".into()),
        ("error", "It is taken.".into()),
    ]);
    hear(&mut ws, &card, Data::map([("made", made)]));
    assert!(text(&ws, &card).contains("It is taken."));
    ws.send(
        SHELL,
        SHELL,
        Data::map([("forget", "c1".into()), ("window", Data::Integer(7))]),
    );
    let revoke = Data::map([("revoke", "window-7".into())]);
    assert!(asked(&mut ws).iter().any(|(_, msg)| *msg == revoke));
}

#[test]
fn a_chat_that_searched_nothing_has_no_card() {
    let (_user, mut ws) = simple("Read notes.md");
    assert!(
        !asked(&mut ws)
            .iter()
            .any(|(_, msg)| msg.get("watch").is_some())
    );
}

const ROWS: &str = r#"{
    { id = "a", from = "Power", subject = "March", text = "58.75", sent = "2025-03-13", body = "All of March." },
    { id = "b", from = "Air", subject = "Lisbon", text = "212.00", sent = "2026-09-02", unread = true },
}"#;

fn state(ws: &Workspace, slot: &str) -> String {
    format!("{:?}", ws.slot(slot).unwrap().state().unwrap())
}

#[test]
fn any_app_lists_its_own_rows() {
    let (_user, mut ws) = drawn(&format!(
        r#"listing {{ id = "x", items = {ROWS}, words = {{ one = "invoice", who = "SHOP" }} }}"#
    ));
    let list = "shell/listing#x";
    let view = text(&ws, list);
    assert!(view.contains("2 invoices") && view.contains("2 Sep 2026"));
    // The newest is on top, and one with a `body` opens by itself.
    ws.send(list, list, Data::map([("move", Data::Integer(1))]));
    ws.send(list, list, Data::map([("move", Data::Integer(1))]));
    ws.send(list, list, "enter".into());
    assert!(text(&ws, list).contains("All of March."));
    assert!(state(&ws, SHELL).contains("open"), "its app hears it too");
    // Where no provider keeps the look, the listing does.
    ws.send(list, list, "look".into());
    let view = text(&ws, list);
    assert!(view.contains("SHOP") && !view.contains("save file"));
}

#[test]
fn another_mod_cannot_drive_a_listing() {
    let (_user, mut ws) = window();
    hear(&mut ws, WINDOW, mail("comfortable"));
    asked(&mut ws);
    ws.send("window-9", WINDOW, Data::map([("open", Data::Integer(1))]));
    assert!(asked(&mut ws).is_empty());
}

const BOX: &str = "shell/account-mail#in";

/// What `account-mail` asked since.
fn asks(ws: &mut Workspace) -> Vec<Data> {
    let sent = ws.take_outbox().into_iter();
    sent.filter(|(to, ..)| to == "accounts")
        .map(|(.., msg)| msg)
        .collect()
}

/// Answers `ask` with `answers`, a JMAP response.
fn reply(ws: &mut Workspace, ask: &Data, answers: &str) {
    let body: serde_json::Value = serde_json::from_str(answers).unwrap();
    let told = Data::map([
        ("reply", ask.get("id").unwrap().clone()),
        ("ok", true.into()),
        ("status", Data::Integer(200)),
        ("body", data(&body)),
    ]);
    ws.send("provider:accounts", BOX, told);
}

/// Answers the one thing it asked, and says what that was.
fn answer(ws: &mut Workspace, answers: &str) -> String {
    let sent = asks(ws);
    assert_eq!(sent.len(), 1, "{sent:?}");
    reply(ws, &sent[0], answers);
    format!("{:?}", sent[0])
}

fn data(value: &serde_json::Value) -> Data {
    match value {
        serde_json::Value::Null => Data::Nil,
        serde_json::Value::Bool(on) => (*on).into(),
        serde_json::Value::Number(number) => Data::Integer(number.as_i64().unwrap()),
        serde_json::Value::String(text) => text.as_str().into(),
        serde_json::Value::Array(list) => Data::List(list.iter().map(data).collect()),
        serde_json::Value::Object(map) => {
            Data::map(map.iter().map(|(key, value)| (key.clone(), data(value))))
        },
    }
}

/// The listing `account-mail` draws now.
fn inner(ws: &Workspace) -> String {
    let view = text(ws, BOX);
    let (_, id) = view.split_once("id: \"list-").unwrap();
    let (id, _) = id.split_once('"').unwrap();
    format!("{BOX}/listing#list-{id}")
}

const SESSION: &str = r#"{ "primaryAccounts": { "urn:ietf:params:jmap:mail": "u1" } }"#;

fn found(id: &str, sent: &str) -> String {
    format!(
        r#"{{ "methodResponses": [["Email/query", {{ "ids": ["{id}"] }}, "rows-ids"], ["Email/get", {{ "list": [{{
            "id": "{id}", "subject": "Subject {id}", "from": [{{ "name": "Ada", "email": "ada@example.com" }}],
            "receivedAt": "{sent}", "preview": "Hello", "size": 84000, "hasAttachment": true, "keywords": {{}} }}] }}, "rows"]] }}"#
    )
}

#[test]
fn an_accounts_inbox_is_a_listing() {
    let (_user, mut ws) = drawn(r#"account_mail { id = "in" }"#);
    let list = inner(&ws);
    assert!(text(&ws, &list).contains("Reading your mail"));
    assert!(answer(&mut ws, SESSION).contains("/jmap/session"));
    let inbox = r#"{ "methodResponses": [["Mailbox/query", { "ids": ["m1"] }, "a"]] }"#;
    assert!(answer(&mut ws, inbox).contains("Mailbox/query"));
    assert!(answer(&mut ws, &found("e1", "2026-03-14T17:22:00Z")).contains("inMailbox"));
    let view = text(&ws, &list);
    assert!(view.contains("Subject e1") && view.contains("1 message"));
    ws.send(&list, &list, Data::map([("open", "e1".into())]));
    let message = r#"{ "methodResponses": [["Email/get", { "list": [{ "id": "e1", "subject": "Subject e1",
        "from": [{ "name": "Ada", "email": "ada@example.com" }], "receivedAt": "2026-03-14T17:22:00Z",
        "textBody": [{ "partId": "1", "type": "text/html" }],
        "bodyValues": { "1": { "value": "<style>p { color: red }</style><p>Fish &amp; chips</p>" } },
        "attachments": [{ "name": "menu.pdf", "size": 84000 }] }] }, "a"]] }"#;
    let ask = answer(&mut ws, message);
    assert!(ask.contains("fetchTextBodyValues") && !ask.contains("/set"));
    let view = text(&ws, &list);
    assert!(
        view.contains("Fish & chips") && view.contains("menu.pdf") && !view.contains("color: red")
    );
    // Its mail is nowhere in what is saved to disk.
    for slot in [BOX, &list] {
        let state = state(&ws, slot);
        assert!(
            !state.contains("Subject") && !state.contains("Fish"),
            "{state}"
        );
    }
}

#[test]
fn an_empty_inbox_can_be_read_again() {
    let (_user, mut ws) = drawn(r#"account_mail { id = "in" }"#);
    let list = inner(&ws);
    answer(&mut ws, SESSION);
    let inbox = r#"{ "methodResponses": [["Mailbox/query", { "ids": ["m1"] }, "a"]] }"#;
    answer(&mut ws, inbox);
    let none = r#"{ "methodResponses": [["Email/get", { "list": [] }, "rows"]] }"#;
    answer(&mut ws, none);
    assert!(offers_refresh(&text(&ws, &list)));
    ws.send(&list, &list, "refresh".into());
    answer(&mut ws, SESSION);
    answer(&mut ws, inbox);
    answer(&mut ws, &found("e1", "2026-03-14T17:22:00Z"));
    assert!(text(&ws, &list).contains("Subject e1"));
}

#[test]
fn an_accounts_search_reads_a_year_at_a_time() {
    let (_user, mut ws) = drawn(
        r#"account_mail { id = "in", search = { 'from:ada "washing machine"' }, pick = "e1" }"#,
    );
    let list = inner(&ws);
    answer(&mut ws, SESSION);
    let span = r#"{ "methodResponses": [
        ["Email/get", { "list": [{ "id": "e2", "receivedAt": "2025-05-01T00:00:00Z" }] }, "oldest"],
        ["Email/get", { "list": [{ "id": "e1", "receivedAt": "2026-02-01T00:00:00Z" }] }, "newest"]] }"#;
    answer(&mut ws, span);
    assert!(text(&ws, &list).contains("Reading 2026"));
    let ask = answer(&mut ws, &found("e1", "2026-02-01T00:00:00Z"));
    for part in [
        "washing machine",
        "ada",
        "2026-01-01T00:00:00Z",
        "2027-01-01T00:00:00Z",
    ] {
        assert!(ask.contains(part), "{part}: {ask}");
    }
    let view = text(&ws, &list);
    assert!(view.contains("Reading 2025") && view.contains("1 of 2 years"));
    assert!(view.contains("Subject e1"));
    // The match opens by itself as it comes, while older years are read.
    let sent = asks(&mut ws);
    assert_eq!(sent.len(), 2, "{sent:?}");
    let (open, year): (Vec<_>, Vec<_>) = sent
        .iter()
        .partition(|ask| format!("{ask:?}").contains("fetchTextBodyValues"));
    assert!(format!("{:?}", year[0]).contains("2025-01-01T00:00:00Z"));
    reply(&mut ws, year[0], &found("e2", "2025-05-01T00:00:00Z"));
    assert!(text(&ws, &list).contains("2 messages found"));
    // It says so when it can't be read.
    let refused = r#"{ "methodResponses": [["error", { "type": "serverFail" }, "a"]] }"#;
    reply(&mut ws, open[0], refused);
    assert!(text(&ws, &list).contains("serverFail"));
}

#[test]
fn an_accounts_search_stops_and_says_what_went_wrong() {
    let (_user, mut ws) = drawn(r#"account_mail { id = "in", search = "a" }"#);
    let list = inner(&ws);
    let refused = Data::map([
        ("ok", false.into()),
        ("error", "the user said no".into()),
        (
            "reply",
            Data::map([("step", "session".into()), ("run", Data::Integer(1))]),
        ),
    ]);
    ws.send("provider:accounts", BOX, refused.clone());
    let view = text(&ws, &list);
    assert!(view.contains("the user said no") && offers_refresh(&view));
    asks(&mut ws);
    ws.send(&list, &list, "refresh".into());
    // An answer to what was asked before says nothing of this.
    ws.send("provider:accounts", BOX, refused);
    let view = text(&ws, &list);
    assert!(view.contains("Reading your mail") && !offers_refresh(&view));
    answer(&mut ws, SESSION);
    let span = r#"{ "methodResponses": [
        ["Email/get", { "list": [{ "id": "e", "receivedAt": "2024-05-01T00:00:00Z" }] }, "oldest"],
        ["Email/get", { "list": [{ "id": "e", "receivedAt": "2026-02-01T00:00:00Z" }] }, "newest"]] }"#;
    answer(&mut ws, span);
    ws.send(&list, &list, "stop".into());
    answer(&mut ws, &found("e1", "2026-02-01T00:00:00Z"));
    assert!(text(&ws, &list).contains("stopped after 1 year"));
    assert!(ws.take_outbox().is_empty(), "it reads no further");
}

#[test]
fn what_a_filter_leaves_out_does_not_open() {
    let (_user, mut ws) = window();
    hear(&mut ws, WINDOW, mail("comfortable"));
    asked(&mut ws);
    ws.send(WINDOW, WINDOW, Data::map([("open", Data::Integer(2))]));
    asked(&mut ws);
    // The other message's year.
    ws.send(WINDOW, WINDOW, Data::map([("year", Data::Integer(2025))]));
    ws.send(WINDOW, WINDOW, "enter".into());
    assert!(asked(&mut ws).is_empty(), "it only selects one that shows");
    ws.send(WINDOW, WINDOW, "enter".into());
    assert_eq!(asked(&mut ws)[0].1, Data::map([("open", Data::Integer(1))]));
}

#[test]
fn a_long_search_of_an_account_reaches_the_listing() {
    let (_user, mut ws) = drawn(r#"account_mail { id = "in", search = "a" }"#);
    let list = inner(&ws);
    answer(&mut ws, SESSION);
    let span = r#"{ "methodResponses": [
        ["Email/get", { "list": [{ "id": "e", "receivedAt": "2013-05-01T00:00:00Z" }] }, "oldest"],
        ["Email/get", { "list": [{ "id": "e", "receivedAt": "2026-02-01T00:00:00Z" }] }, "newest"]] }"#;
    answer(&mut ws, span);
    for year in (2013..=2026).rev() {
        let rows: Vec<String> = (0..100)
            .map(|at| {
                format!(
                    r#"{{ "id": "{year}-{at}", "subject": "S", "from": [{{ "name": "Ada", "email": "a@example.com" }}],
                    "receivedAt": "{year}-02-01T00:00:00Z", "preview": "Hello", "size": 84000, "hasAttachment": false, "keywords": {{}} }}"#
                )
            })
            .collect();
        let rows = rows.join(",");
        answer(
            &mut ws,
            &format!(r#"{{ "methodResponses": [["Email/get", {{ "list": [{rows}] }}, "rows"]] }}"#),
        );
    }
    assert!(text(&ws, &list).contains("1400 messages found"));
    // A listing drawn anew hears it all again.
    ws.send(&list, BOX, Data::map([("watch", true.into())]));
    assert!(text(&ws, &list).contains("1400 messages found"));
}

#[test]
fn an_accounts_mail_follows_what_it_is_asked_for() {
    let (user, mut ws) = drawn(
        r#"account_mail { id = "in", search = app.wants and app.wants.search, pick = app.wants and app.wants.pick }"#,
    );
    drop(user);
    let first = inner(&ws);
    answer(&mut ws, SESSION);
    let inbox = r#"{ "methodResponses": [["Mailbox/query", { "ids": ["m1"] }, "a"]] }"#;
    answer(&mut ws, inbox);
    answer(&mut ws, &found("e1", "2026-03-14T17:22:00Z"));
    // Only the pick changes: it opens, and nothing else is read again.
    ws.set_host("wants", Data::map([("pick", "e1".into())]));
    let picked = inner(&ws);
    assert_ne!(first, picked);
    let ask = format!("{:?}", asks(&mut ws));
    assert!(ask.contains("fetchTextBodyValues") && !ask.contains("/jmap/session"));
    ws.set_host("wants", Data::map([("search", "a".into())]));
    let list = inner(&ws);
    assert!(text(&ws, &list).contains("Reading your mail"));
    assert!(answer(&mut ws, SESSION).contains("/jmap/session"));
}

#[test]
fn a_search_that_found_nothing_says_so_where_the_rows_would_be() {
    for (state, error, says) in [
        (
            "failed",
            Some("unknown flag: --snippet"),
            "The search failed",
        ),
        ("done", None, "No messages found"),
        ("stopped", None, "stopped before it found any"),
    ] {
        let (_user, mut ws) = window();
        let mut search = vec![
            ("text", "after:2026-12-01".into()),
            ("state", state.into()),
            ("found", Data::Integer(0)),
            ("read", Data::Integer(1)),
            ("years", Data::Integer(1)),
        ];
        search.extend(error.map(|error| ("error", error.into())));
        let told = Data::map([
            ("state", "ready".into()),
            ("afresh", true.into()),
            ("searches", Data::List(vec![Data::map(search)])),
        ]);
        hear(&mut ws, WINDOW, Data::map([("listing", told)]));
        let view = text(&ws, WINDOW);
        assert!(view.contains(says), "{state}: {view}");
        assert!(error.is_none_or(|error| view.contains(error)), "{view}");
    }
}

#[test]
fn the_console_keeps_the_height_the_open_row_was_dragged_to() {
    let (_user, mut ws) = drawn(&format!(
        r#"listing {{ id = "x", items = {ROWS}, look = "console" }}"#
    ));
    let list = "shell/listing#x";
    ws.send(list, list, Data::map([("open", "a".into())]));
    let dragged = |height| {
        let sizes = Data::List(vec![Data::Integer(300), Data::Integer(height)]);
        Data::map([("msg", "sized".into()), ("sizes", sizes)])
    };
    ws.send(list, list, dragged(412));
    assert!(state(&ws, list).contains("412"), "{}", state(&ws, list));
    // A closed pane reports no height; the dragged one stays.
    ws.send(list, list, "close".into());
    ws.send(list, list, dragged(0));
    assert!(state(&ws, list).contains("412"));
    assert!(text(&ws, list).contains("412"), "the pane takes it");
}

#[test]
fn replies_are_one_thread_which_unfolds_as_it_is_walked() {
    let rows = r#"{
        { id = "new", from = "Bot", subject = "Re: [acme/site] Fix the menu (PR #7)", sent = "2026-09-03T10:05:00Z" },
        { id = "other", from = "Shop", subject = "Invoice", sent = "2026-09-03T09:00:00Z" },
        { id = "old", from = "Ada", subject = "[acme/site] Fix the menu (PR #7)", sent = "2026-09-02T08:00:00Z" },
        { id = "rent", from = "Flat", subject = "Invoice", sent = "2026-09-01T08:00:00Z" },
    }"#;
    let (_user, mut ws) = drawn(&format!(r#"listing {{ id = "x", items = {rows} }}"#));
    let list = "shell/listing#x";
    let view = text(&ws, list);
    // The title without what GitHub adds, and the two shops' apart.
    assert!(
        view.contains("\"Fix the menu\"") && view.contains("site #7"),
        "{view}"
    );
    assert_eq!(view.matches("\"Invoice\"").count(), 2);
    assert!(!view.contains("\"Ada\""), "folded");
    ws.send(list, list, Data::map([("move", Data::Integer(1))]));
    let view = text(&ws, list);
    assert!(
        view.contains("\"Ada\""),
        "the selected thread unfolds: {view}"
    );
    // The next one down is the older message, not the newer invoice.
    ws.send(list, list, Data::map([("move", Data::Integer(1))]));
    assert!(state(&ws, list).contains("\"old\""), "{}", state(&ws, list));
}

#[test]
fn a_look_switch_keeps_the_selected_message_in_sight() {
    // As threads, the reply stands under the first; as lines, last.
    let rows = r#"{
        { id = "x", from = "Ada", subject = "Plan", sent = "2026-09-03" },
        { id = "y", from = "Air", subject = "Lisbon", sent = "2026-09-02" },
        { id = "z", from = "Bo", subject = "Re: Plan", sent = "2026-09-01" },
    }"#;
    let (_user, mut ws) = drawn(&format!(r#"listing {{ id = "x", items = {rows} }}"#));
    let list = "shell/listing#x";
    ws.send(list, list, Data::map([("open", "y".into())]));
    ws.send(list, list, "close".into());
    ws.send(list, list, "look".into());
    let view = text(&ws, list);
    assert!(view.contains("to: Row(2)"), "y is the second line: {view}");
}
