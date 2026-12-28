//! Simple's Linear plugin (`examples/plugins/linear`): what it asks of the
//! `accounts` provider, that a change shows at once and is taken back when
//! Linear refuses, and that agents only propose.
use {
    super::plugin_packages::{Opened, data, host, sent, simple, state, tell, words},
    crate::{Data, Request, SHELL, Workspace},
    serde_json::{Value, json},
};

#[path = "linear_plugin/answers.rs"]
mod answers;

/// The plugin as Simple's activity bar shows it, and as agents ask it.
const PLUGIN: &str = "linear#shown";
const BASE: &str = "linear";
const ACCOUNTS: &str = "provider:accounts";

fn accounts(status: &str, granted: bool) -> Value {
    let grants = if granted {
        json!([{ "party": "linear", "account": "linear" }])
    } else {
        json!([])
    };
    json!({
        "services": [{ "id": "linear", "name": "Linear", "auth": { "status": status } }],
        "asks": [], "grants": grants, "denied": [],
    })
}

fn told_accounts(ws: &mut Workspace, status: &str, granted: bool) {
    host(ws, "accounts", accounts(status, granted));
}

/// Simple with the plugin open, which has asked nothing yet.
fn opened() -> Opened {
    let (user, mut ws) = simple("linear");
    host(&mut ws, "accounts", accounts("signed_out", false));
    ws.send(SHELL, SHELL, data(json!({ "activity": "linear" })));
    (user, ws)
}

/// A request sent: the step it is answered with, its query and variables.
struct Asked {
    step: Data,
    query: String,
    variables: Value,
}

fn asked(ws: &mut Workspace) -> Vec<Asked> {
    (sent(ws, "accounts").into_iter())
        // The shell tells the provider things of its own.
        .filter(|msg| msg.get("request").is_some())
        .map(|msg| {
            let request = msg.get("request").expect("a request");
            assert_eq!(request.get("account"), Some(&"linear".into()));
            assert_eq!(request.get("path"), Some(&"/graphql".into()));
            let Some(Data::String(body)) = request.get("body") else {
                panic!("no body: {request:?}");
            };
            let body: Value = serde_json::from_str(body).expect("JSON");
            Asked {
                step: msg.get("id").cloned().expect("an id"),
                query: body["query"].as_str().expect("a query").to_owned(),
                variables: body["variables"].clone(),
            }
        })
        .collect()
}

fn reply(ws: &mut Workspace, asked: &Asked, body: Value) {
    let msg = Data::map([
        ("reply", asked.step.clone()),
        ("ok", true.into()),
        ("status", 200.into()),
        ("body", data(body)),
    ]);
    ws.send(ACCOUNTS, PLUGIN, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn issue(key: &str, title: &str, state: &str, priority: u8) -> Value {
    json!({
        "identifier": key, "title": title, "url": format!("https://linear.app/acme/issue/{key}"),
        "priority": priority, "state": { "id": state }, "labels": { "nodes": [] },
        "children": { "nodes": [] }, "attachments": { "nodes": [] },
    })
}

/// Answers all that is asked while the app loads.
fn answer(ws: &mut Workspace, issues: &Value) {
    loop {
        let all = asked(ws);
        if all.is_empty() {
            return;
        }
        for one in all {
            let body = if one.query.contains("viewer") {
                json!({ "viewer": { "id": "u1", "displayName": "Nadia" },
                    "teams": { "nodes": [{ "id": "t1", "key": "APP", "name": "App team" }] } })
            } else if one.query.contains("activeCycle") {
                json!({
                    "team": {
                        "id": "t1", "name": "App team", "issueEstimationType": "fibonacci",
                        "activeCycle": { "id": "c1", "number": 31 },
                        "states": { "nodes": [
                            { "id": "s-done", "name": "Done", "type": "completed", "color": "#5e6ad2", "position": 4 },
                            { "id": "s-todo", "name": "Todo", "type": "unstarted", "color": "#94a3b8", "position": 2 },
                            { "id": "s-doing", "name": "In Progress", "type": "started", "color": "#f59e0b", "position": 3 },
                        ] },
                        "members": { "nodes": [
                            { "id": "u1", "displayName": "Nadia", "active": true },
                            { "id": "u2", "displayName": "Theo", "active": true },
                        ] },
                        "projects": { "nodes": [{ "id": "p1", "name": "Sign-in rewrite" }] },
                    },
                    "issueLabels": { "nodes": [{ "id": "l1", "name": "Bug", "color": "#ef4444" }] },
                })
            } else {
                assert!(one.query.contains("issues(first: 50"), "{}", one.query);
                json!({ "issues": { "pageInfo": { "hasNextPage": false }, "nodes": issues } })
            };
            reply(ws, &one, json!({ "data": body }));
        }
    }
}

fn two() -> Value {
    json!([
        issue("APP-214", "Sign-in loops", "s-doing", 1),
        issue("APP-226", "Rate-limit resets", "s-todo", 0),
    ])
}

/// Simple with the plugin open, signed in, showing two issues.
fn loaded() -> Opened {
    let (user, mut ws) = opened();
    told_accounts(&mut ws, "signed_in", true);
    answer(&mut ws, &two());
    (user, ws)
}

fn click(ws: &mut Workspace, msg: Value) {
    tell(ws, PLUGIN, PLUGIN, msg);
}

fn call(ws: &mut Workspace, tool: &str, args: Value) -> Result<String, String> {
    ws.take_requests();
    tell(
        ws,
        BASE,
        BASE,
        json!({ "tool": tool, "args": args, "call": "c1" }),
    );
    let answers: Vec<_> = (ws.take_requests().into_iter())
        .filter_map(|(from, request)| match request {
            // The app takes an answer only from the mod that was asked.
            Request::Answer(answer) => {
                assert_eq!((from.as_str(), answer.call.as_str()), (BASE, "c1"));
                Some(answer.told)
            },
            _ => None,
        })
        .collect();
    let [told] = &answers[..] else {
        panic!("not one answer: {answers:?}");
    };
    told.clone()
}

#[test]
fn nothing_is_asked_before_the_user_connects() {
    let (_user, mut ws) = opened();
    told_accounts(&mut ws, "signed_out", false);
    assert!(asked(&mut ws).is_empty());
    assert!(words(&ws, PLUGIN).contains("Connect Linear"));
    // Signed in for a chat, say: this app still has to be allowed.
    told_accounts(&mut ws, "signed_in", false);
    assert!(asked(&mut ws).is_empty());
    click(&mut ws, "connect".into());
    assert_eq!(asked(&mut ws).len(), 1);
}

/// Its keys work as soon as it is on screen.
#[test]
fn keys_do_nothing_before_a_team_is_there() {
    let (_user, mut ws) = opened();
    let press = |ws: &mut Workspace| {
        for key in ["next", "previous", "enter", "check", "new", "back"] {
            click(ws, key.into());
        }
    };
    press(&mut ws);
    assert!(asked(&mut ws).is_empty());
    told_accounts(&mut ws, "signed_in", true);
    let loading = asked(&mut ws).len();
    assert!(loading > 0);
    press(&mut ws);
    assert!(asked(&mut ws).is_empty());
}

/// An issue read for an agent is told once Linear has answered.
#[test]
fn an_agent_reads_an_issue() {
    let (_user, mut ws) = loaded();
    ws.take_requests();
    let msg = json!({ "tool": "read_issue", "args": { "issue": "app-214" }, "call": "c1" });
    tell(&mut ws, BASE, BASE, msg);
    let read = one(&mut ws);
    let mut node = issue("APP-214", "Sign-in loops", "s-doing", 1);
    node["description"] = "After an hour away.".into();
    reply(&mut ws, &read, json!({ "data": { "issue": node } }));
    let requests = ws.take_requests();
    let [(from, Request::Answer(answer))] = &requests[..] else {
        panic!("{requests:?}");
    };
    assert_eq!(from, BASE);
    assert!(
        (answer.told.as_ref().unwrap()).contains("After an hour away."),
        "{answer:?}"
    );
}

#[test]
fn issues_show_as_a_list_a_board_and_one_open() {
    let (_user, mut ws) = loaded();
    let list = words(&ws, PLUGIN);
    assert!(
        list.contains("App team") && list.contains("My issues"),
        "{list}"
    );
    click(&mut ws, json!({ "view": "board" }));
    let board = words(&ws, PLUGIN);
    assert!(board.contains("Sign-in loops"), "{board}");
    assert!(board.contains("In Progress"), "{board}");

    click(&mut ws, json!({ "open": "APP-214" }));
    let all = asked(&mut ws);
    let [one] = &all[..] else {
        panic!("one question")
    };
    assert_eq!(one.variables, json!({ "id": "APP-214" }));
    let mut node = issue("APP-214", "Sign-in loops", "s-doing", 1);
    node["description"] = "After an hour away.".into();
    node["createdAt"] = "2026-12-01T10:00:00Z".into();
    node["comments"] = json!({ "nodes": [{ "id": "k1", "body": "Three more reports.", "createdAt": "2026-12-02T10:00:00Z", "user": { "displayName": "Theo" } }] });
    reply(&mut ws, one, json!({ "data": { "issue": node } }));
    let open = words(&ws, PLUGIN);
    assert!(open.contains("Activity") && open.contains("Theo"), "{open}");
}

/// What the issues say is Linear's: it stays off the disk, and goes as the
/// user signs out.
#[test]
fn issues_are_not_saved_and_go_with_the_account() {
    let (_user, mut ws) = loaded();
    let saved = ws.slot(PLUGIN).unwrap().state().unwrap().unwrap();
    assert!(!format!("{saved:?}").contains("Sign-in loops"), "{saved:?}");
    click(&mut ws, json!({ "view": "board" }));
    told_accounts(&mut ws, "signed_out", false);
    let shown = words(&ws, PLUGIN);
    assert!(!shown.contains("Sign-in loops"), "{shown}");
    assert!(shown.contains("Connect Linear"), "{shown}");
}

#[test]
fn a_change_shows_at_once_and_goes_back_when_refused() {
    let (_user, mut ws) = loaded();
    click(&mut ws, json!({ "view": "board" }));
    // Dragged to Done.
    let drop = json!({ "over": "s-done", "phase": "drop", "carry": { "issue": "APP-214" } });
    click(&mut ws, drop.clone());
    let all = asked(&mut ws);
    let [one] = &all[..] else {
        panic!("one change")
    };
    assert!(
        one.query
            .starts_with("mutation($id: String!, $input: IssueUpdateInput!)")
    );
    assert_eq!(
        one.variables,
        json!({ "id": "APP-214", "input": { "stateId": "s-done" } })
    );
    // It is there already, so the same again asks nothing.
    click(&mut ws, drop);
    assert!(asked(&mut ws).is_empty());
    reply(
        &mut ws,
        one,
        json!({ "errors": [{ "message": "no", "extensions": { "userPresentableMessage": "You may not." } }] }),
    );
    assert!(words(&ws, PLUGIN).contains("APP-214 was not changed: You may not."));
    // It is read anew, as only Linear knows how it stands.
    assert_eq!(asked(&mut ws).len(), 1);
    click(
        &mut ws,
        json!({ "over": "s-doing", "phase": "drop", "carry": { "issue": "APP-214" } }),
    );
    assert!(asked(&mut ws).is_empty(), "it is back where it was");
}

#[test]
fn a_picker_sets_a_field_or_clears_it() {
    let (_user, mut ws) = loaded();
    let mut pick = |field: &str, id: &str| {
        click(&mut ws, json!({ "pick": field, "of": "APP-226" }));
        click(&mut ws, json!({ "set": id }));
        let all = asked(&mut ws);
        assert_eq!(all.len(), 1, "{field}");
        // The next of a field waits for the one before.
        accept(&mut ws, &all[0]);
        all[0].variables["input"].clone()
    };
    assert_eq!(pick("assignee", "u2"), json!({ "assigneeId": "u2" }));
    assert_eq!(pick("assignee", "none"), json!({ "assigneeId": null }));
    assert_eq!(pick("priority", "2"), json!({ "priority": 2 }));
    assert_eq!(
        pick("due", "2027-01-31"),
        json!({ "dueDate": "2027-01-31" })
    );
    assert_eq!(pick("estimate", "5"), json!({ "estimate": 5 }));
    assert_eq!(pick("cycle", "c1"), json!({ "cycleId": "c1" }));
    assert_eq!(pick("project", "p1"), json!({ "projectId": "p1" }));
    assert_eq!(pick("labels", "l1"), json!({ "addedLabelIds": ["l1"] }));
}

#[test]
fn several_change_together_and_a_new_one_is_created() {
    let (_user, mut ws) = loaded();
    click(&mut ws, json!({ "check": "APP-214" }));
    click(&mut ws, json!({ "check": "APP-226" }));
    assert!(words(&ws, PLUGIN).contains("2 selected"));
    click(&mut ws, json!({ "pick": "assignee", "of": "checked" }));
    click(&mut ws, json!({ "set": "u1" }));
    let all = asked(&mut ws);
    assert_eq!(all.len(), 2);
    for one in &all {
        reply(
            &mut ws,
            one,
            json!({ "data": { "issueUpdate": { "success": true } } }),
        );
    }

    click(&mut ws, json!({ "new": "s-todo" }));
    click(&mut ws, "create".into());
    assert!(asked(&mut ws).is_empty(), "it has no title");
    click(
        &mut ws,
        json!({ "msg": "draft-title", "value": "Say \"hi\"" }),
    );
    click(&mut ws, "create".into());
    let all = asked(&mut ws);
    let [one] = &all[..] else {
        panic!("one issue")
    };
    assert_eq!(
        one.variables["input"],
        json!({ "teamId": "t1", "title": "Say \"hi\"", "stateId": "s-todo", "priority": 0 })
    );
    let made = json!({ "issueCreate": { "success": true, "issue": { "identifier": "APP-227" } } });
    reply(&mut ws, one, json!({ "data": made }));
    answer(&mut ws, &two());
    assert!(words(&ws, PLUGIN).contains("Created APP-227."));
    assert_eq!(state(&ws, PLUGIN, "draft"), None);
}

#[test]
fn an_agent_proposes_and_the_user_applies() {
    let (_user, mut ws) = loaded();
    let listed = call(&mut ws, "issues", json!({ "find": "rate" })).unwrap();
    assert!(
        listed.contains("APP-226 | Rate-limit resets | Todo"),
        "{listed}"
    );
    assert!(!listed.contains("APP-214"), "{listed}");
    let wrong = call(
        &mut ws,
        "propose",
        json!({ "issue": "APP-226", "assignee": "Zed" }),
    );
    assert!(wrong.unwrap_err().contains("Nadia, Theo"));

    let args = json!({ "issue": "app-226", "assignee": "theo", "priority": "medium" });
    call(&mut ws, "propose", args).unwrap();
    assert!(asked(&mut ws).is_empty(), "nothing changes yet");
    let shown = words(&ws, PLUGIN);
    assert!(
        shown.contains("An agent proposes to change APP-226"),
        "{shown}"
    );
    click(&mut ws, "apply-all".into());
    let inputs: Vec<Value> = (asked(&mut ws).into_iter())
        .map(|one| one.variables["input"].clone())
        .collect();
    assert_eq!(inputs, [
        json!({ "assigneeId": "u2" }),
        json!({ "priority": 3 })
    ]);
    assert!(!words(&ws, PLUGIN).contains("An agent proposes"));
}

/// Agents ask the mod itself, which has no issues: the app shown does.
#[test]
fn agents_are_told_when_the_app_is_closed() {
    let (_user, mut ws) = loaded();
    assert!(call(&mut ws, "issues", json!({})).is_ok());
    ws.send(SHELL, SHELL, data(json!({ "activity": false })));
    assert!(ws.slot(PLUGIN).is_none());
    let refused = call(&mut ws, "issues", json!({})).unwrap_err();
    assert!(refused.contains("not open"), "{refused}");
}

/// Its clicks change issues without another question, so no other mod may
/// send it any.
#[test]
fn only_the_app_shown_changes_issues_and_no_other_mod_drives_it() {
    let settings = include_str!("../../../../apps/simple/providers/accounts/provider.toml");
    let apps = settings.lines().find(|line| line.starts_with("apps"));
    assert!(apps.unwrap().contains(&format!("\"{PLUGIN}\"")));

    let (_user, mut ws) = loaded();
    let msg = json!({ "over": "s-done", "phase": "drop", "carry": { "issue": "APP-214" } });
    ws.send("window-1", PLUGIN, data(msg));
    assert!(asked(&mut ws).is_empty());
}

fn refuse(ws: &mut Workspace, asked: &Asked) {
    reply(ws, asked, json!({ "errors": [{ "message": "no" }] }));
}

fn accept(ws: &mut Workspace, asked: &Asked) {
    let done = json!({ "issueUpdate": { "success": true } });
    reply(ws, asked, json!({ "data": done }));
}

fn one(ws: &mut Workspace) -> Asked {
    let mut all = asked(ws);
    assert_eq!(all.len(), 1);
    all.remove(0)
}

fn set(ws: &mut Workspace, field: &str, id: &str) {
    click(ws, json!({ "pick": field, "of": "APP-226" }));
    click(ws, json!({ "set": id }));
}

/// Two changes of one field: the second waits for the first, so a refusal of
/// either leaves what Linear holds.
#[test]
fn changes_of_one_field_go_one_at_a_time() {
    for (first, second, left) in [(false, true, "Theo"), (true, false, "Nadia")] {
        let (_user, mut ws) = loaded();
        set(&mut ws, "assignee", "u1");
        let nadia = one(&mut ws);
        set(&mut ws, "assignee", "u2");
        assert!(asked(&mut ws).is_empty(), "it waits");
        // Another field does not.
        set(&mut ws, "priority", "2");
        let priority = one(&mut ws);
        accept(&mut ws, &priority);
        let answer = |ws: &mut Workspace, one: &Asked, well| match well {
            true => accept(ws, one),
            false => refuse(ws, one),
        };
        answer(&mut ws, &nadia, first);
        let theo = one(&mut ws);
        assert_eq!(theo.variables["input"], json!({ "assigneeId": "u2" }));
        answer(&mut ws, &theo, second);
        let listed = call(&mut ws, "issues", json!({ "find": "226" })).unwrap();
        assert!(listed.contains(&format!("assignee: {left}")), "{listed}");
        // After a refusal it is read anew, as only Linear knows.
        assert_eq!(one(&mut ws).variables, json!({ "id": "APP-226" }));
    }
}

#[test]
fn a_new_issues_answer_leaves_the_next_draft() {
    let (_user, mut ws) = loaded();
    let title =
        |ws: &Workspace| state(ws, PLUGIN, "draft").and_then(|one| one.get("title").cloned());
    click(&mut ws, "new".into());
    click(&mut ws, json!({ "msg": "draft-title", "value": "First" }));
    click(&mut ws, "create".into());
    let first = one(&mut ws);
    click(&mut ws, "new".into());
    assert_eq!(title(&ws), Some("".into()), "the first is on its way");
    click(&mut ws, json!({ "msg": "draft-title", "value": "Second" }));
    let made = json!({ "issueCreate": { "success": true, "issue": { "identifier": "APP-227" } } });
    reply(&mut ws, &first, json!({ "data": made }));
    assert_eq!(title(&ws), Some("Second".into()));
}

/// The words of a description are the user's until Linear has them.
#[test]
fn a_refused_description_goes_back_to_the_editor() {
    let (_user, mut ws) = loaded();
    click(&mut ws, json!({ "open": "APP-214" }));
    let read = one(&mut ws);
    let mut node = issue("APP-214", "Sign-in loops", "s-doing", 1);
    node["description"] = "Old words".into();
    reply(&mut ws, &read, json!({ "data": { "issue": node } }));
    let write = |ws: &mut Workspace, text: &str| {
        click(ws, "write-text".into());
        click(ws, json!({ "msg": "text", "value": text }));
    };
    let editing = |ws: &Workspace| words(ws, PLUGIN).contains("| Save");
    write(&mut ws, "New words");
    click(&mut ws, "save-text".into());
    assert!(!editing(&ws));
    let sent = one(&mut ws);
    refuse(&mut ws, &sent);
    assert!(editing(&ws));
    asked(&mut ws);
    click(&mut ws, "save-text".into());
    assert_eq!(
        one(&mut ws).variables["input"],
        json!({ "description": "New words" })
    );

    // Those not saved yet wait while another issue is read.
    write(&mut ws, "Newer words");
    click(&mut ws, json!({ "open": "APP-226" }));
    assert!(!editing(&ws));
    click(&mut ws, json!({ "open": "APP-214" }));
    assert!(editing(&ws));
}

/// A refresh gives new issues: what is known of the one open is of the same.
#[test]
fn a_refresh_keeps_one_copy_of_an_open_issue() {
    let (_user, mut ws) = loaded();
    click(&mut ws, json!({ "open": "APP-214" }));
    let read = one(&mut ws);
    let node = issue("APP-214", "Sign-in loops", "s-doing", 1);
    reply(&mut ws, &read, json!({ "data": { "issue": node } }));
    click(&mut ws, "close".into());
    click(&mut ws, "refresh".into());
    answer(&mut ws, &two());
    click(
        &mut ws,
        json!({ "over": "s-done", "phase": "drop", "carry": { "issue": "APP-214" } }),
    );
    assert_eq!(asked(&mut ws).len(), 1);
    // The agent is told of the detail, the list of the issue in it.
    click(&mut ws, json!({ "open": "APP-214" }));
    assert!(words(&ws, PLUGIN).contains("Done"));
}

/// A read asked before a change was made may be answered after Linear took
/// it, and says what was.
#[test]
fn a_late_read_does_not_undo_a_change() {
    let line = |ws: &mut Workspace| call(ws, "issues", json!({ "find": "226" })).unwrap();
    let old = |ws: &mut Workspace, read: &Asked| {
        let mut node = issue("APP-226", "Renamed elsewhere", "s-todo", 0);
        node["description"] = "Old words".into();
        reply(ws, read, json!({ "data": { "issue": node } }));
    };
    let (_user, mut ws) = loaded();
    click(&mut ws, json!({ "open": "APP-226" }));
    let late = one(&mut ws);
    set(&mut ws, "priority", "2");
    let change = one(&mut ws);
    accept(&mut ws, &change);
    let fresh = one(&mut ws);
    old(&mut ws, &late);
    let listed = line(&mut ws);
    assert!(listed.contains("priority: high"), "{listed}");
    assert!(listed.contains("Renamed elsewhere"), "{listed}");
    // One asked after it is believed, and one asked before that is not.
    let node = issue("APP-226", "Renamed again", "s-doing", 4);
    reply(&mut ws, &fresh, json!({ "data": { "issue": node } }));
    old(&mut ws, &late);
    let listed = line(&mut ws);
    assert!(listed.contains("priority: low"), "{listed}");
    assert!(listed.contains("Renamed again"), "{listed}");
}

/// The same for a list whose pages come while an issue is changed.
#[test]
fn a_late_list_does_not_undo_a_change() {
    let (_user, mut ws) = loaded();
    click(&mut ws, "refresh".into());
    let find = |all: Vec<Asked>| {
        (all.into_iter())
            .find(|one| one.query.contains("issues(first"))
            .expect("the list")
    };
    let first = find(asked(&mut ws));
    set(&mut ws, "priority", "2");
    let before = one(&mut ws);
    accept(&mut ws, &before);
    let page = json!({ "hasNextPage": true, "endCursor": "e1" });
    reply(
        &mut ws,
        &first,
        json!({ "data": { "issues": { "pageInfo": page, "nodes": two() } } }),
    );
    let second = find(asked(&mut ws));
    set(&mut ws, "assignee", "u2");
    let between = one(&mut ws);
    accept(&mut ws, &between);
    let page = json!({ "hasNextPage": false });
    reply(
        &mut ws,
        &second,
        json!({ "data": { "issues": { "pageInfo": page, "nodes": [] } } }),
    );
    let listed = call(&mut ws, "issues", json!({ "find": "226" })).unwrap();
    assert!(listed.contains("priority: high"), "{listed}");
    assert!(listed.contains("assignee: Theo"), "{listed}");
    // Asked anew, Linear is believed again.
    click(&mut ws, "refresh".into());
    answer(&mut ws, &two());
    let listed = call(&mut ws, "issues", json!({ "find": "226" })).unwrap();
    assert!(listed.contains("priority: none"), "{listed}");
}

/// Of an issue's own read and a list's, the one asked last is believed,
/// whichever is answered first, also over a change made before it.
#[test]
fn the_read_asked_last_is_believed() {
    let line = |ws: &mut Workspace| call(ws, "issues", json!({ "find": "226" })).unwrap();
    let read = |ws: &mut Workspace, asked: &Asked, priority| {
        let node = issue("APP-226", "Rate-limit resets", "s-todo", priority);
        reply(ws, asked, json!({ "data": { "issue": node } }));
    };
    let list = |ws: &mut Workspace, asked: &Asked| {
        let page = json!({ "pageInfo": { "hasNextPage": false }, "nodes": two() });
        reply(ws, asked, json!({ "data": { "issues": page } }));
    };
    let find = |ws: &mut Workspace| {
        (asked(ws).into_iter())
            .find(|one| one.query.contains("issues(first"))
            .expect("the list")
    };
    let (_user, mut ws) = loaded();
    click(&mut ws, "refresh".into());
    let refresh = find(&mut ws);
    set(&mut ws, "priority", "2");
    let change = one(&mut ws);
    accept(&mut ws, &change);
    click(&mut ws, json!({ "open": "APP-226" }));
    let opened = one(&mut ws);
    read(&mut ws, &opened, 4);
    list(&mut ws, &refresh);
    let listed = line(&mut ws);
    assert!(listed.contains("priority: low"), "{listed}");

    // The other way round: the list is asked after the issue.
    let (_user, mut ws) = loaded();
    click(&mut ws, json!({ "open": "APP-226" }));
    let opened = one(&mut ws);
    click(&mut ws, "refresh".into());
    let refresh = find(&mut ws);
    list(&mut ws, &refresh);
    read(&mut ws, &opened, 4);
    let listed = line(&mut ws);
    assert!(listed.contains("priority: none"), "{listed}");
}

#[test]
fn an_agent_proposes_to_clear_a_priority() {
    let (_user, mut ws) = loaded();
    let args = json!({ "issue": "APP-214", "priority": "none" });
    call(&mut ws, "propose", args).unwrap();
    click(&mut ws, "apply-all".into());
    assert_eq!(one(&mut ws).variables["input"], json!({ "priority": 0 }));
}

/// The provider makes what is clicked in `linear#shown`, so another mod that
/// draws the app has one of its own, which asks as that mod.
#[test]
fn another_mod_that_draws_the_app_does_not_get_its_name() {
    let (_user, mut ws) = loaded();
    let mount = crate::Instance {
        of: crate::InstanceOf::Mod("linear".to_owned()),
        id: "shown".to_owned(),
        props: data(json!({ "shown": true })),
    };
    assert_eq!(mount.key("shell/app-chat#c"), PLUGIN);
    assert_eq!(mount.key("evil"), "evil/linear#shown");
    // Nor is a card of another's taken for one of its own.
    let drop = json!({ "over": "s-done", "phase": "drop", "carry": { "issue": "APP-214" }, "from": "evil" });
    click(&mut ws, drop);
    assert!(asked(&mut ws).is_empty());
}

/// The most issues it shows, moved through one at a time. Run it in release:
/// `cargo test --release -p moonframe-core --lib linear_plugin::cost -- --ignored --nocapture`
#[test]
#[ignore = "timing samples"]
fn cost_of_a_full_team() {
    let (_user, mut ws) = opened();
    told_accounts(&mut ws, "signed_in", true);
    let states = ["s-doing", "s-todo", "s-done"];
    let many: Vec<Value> = (0..250)
        .map(|n| {
            issue(
                &format!("APP-{n}"),
                "Sign-in loops",
                states[n % 3],
                (n % 5) as u8,
            )
        })
        .collect();
    answer(&mut ws, &many.into());
    // As many rows as a window shows, and some around them.
    let window = crate::ListWindow { start: 0, len: 30 };
    let _ = ws.set_list_window(PLUGIN, "issues-list", window);
    for view in ["list", "board"] {
        click(&mut ws, json!({ "view": view }));
        let mut took: Vec<_> = (0..50)
            .map(|_| {
                let started = std::time::Instant::now();
                click(&mut ws, "next".into());
                started.elapsed()
            })
            .collect();
        took.sort();
        eprintln!("{view}: median {:?}, slowest {:?}", took[25], took[49]);
    }
}
