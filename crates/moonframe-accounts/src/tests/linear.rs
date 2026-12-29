//! Linear: which requests change something, and that only our own app may
//! make a change on a click.

use super::*;

const UPDATE: &str = "mutation($id: String!, $input: IssueUpdateInput!) { issueUpdate(id: $id, input: $input) { success } }";
const CREATE: &str = "mutation($input: IssueCreateInput!) { issueCreate(input: $input) { success issue { identifier url } } }";
const COMMENT: &str =
    "mutation($input: CommentCreateInput!) { commentCreate(input: $input) { success } }";

fn need(query: &str, variables: Value) -> Result<Need, String> {
    find("linear").unwrap().need(&Call {
        method: Method::Post,
        path: "/graphql".to_owned(),
        body: Some(json!({ "query": query, "variables": variables })),
    })
}

fn change(what: &str) -> Result<Need, String> {
    Ok(Need::Change(what.to_owned()))
}

#[test]
fn queries_read_and_three_mutations_say_what_they_change() {
    assert_eq!(need("{ viewer { id } }", json!({})), Ok(Need::Read));
    let update = |input: Value| need(UPDATE, json!({ "id": "APP-12", "input": input }));
    assert_eq!(
        update(json!({ "stateId": "s", "assigneeId": null })),
        change("change the assignee, status of APP-12")
    );
    assert_eq!(
        update(json!({ "addedLabelIds": ["a"], "removedLabelIds": ["b"] })),
        change("change the labels of APP-12")
    );
    let spread = UPDATE.replace(' ', "\n  ");
    let input = json!({ "id": "APP-12", "input": { "priority": 2 } });
    assert_eq!(
        need(&spread, input),
        change("change the priority of APP-12")
    );
    assert_eq!(
        need(
            CREATE,
            json!({ "input": { "teamId": "t", "title": "Fix it" } })
        ),
        change("create an issue")
    );
    assert_eq!(
        need(
            COMMENT,
            json!({ "input": { "issueId": "APP-12", "body": "Hi" } })
        ),
        change("comment on APP-12")
    );
}

#[test]
fn nothing_else_changes_an_issue() {
    let input = json!({ "id": "APP-12", "input": { "priority": 2 } });
    for query in [
        "mutation { issueDelete(id: \"APP-12\") { success } }",
        &format!("{UPDATE} mutation B {{ x }}"),
        "subscription { x }",
        "query A { viewer { id } } mutation B { x }",
    ] {
        assert!(need(query, input.clone()).is_err(), "{query}");
    }
    for variables in [
        json!({}),
        json!({ "id": "APP-12", "input": {} }),
        json!({ "id": "APP-12", "input": { "trashed": true } }),
        json!({ "id": "APP-12", "input": { "teamId": "other" } }),
        json!({ "id": "9f0c-1d", "input": { "priority": 2 } }),
        json!({ "id": "APP-12\n", "input": { "priority": 2 } }),
        json!({ "id": "APP-12", "input": { "priority": 2 }, "more": 1 }),
    ] {
        assert!(need(UPDATE, variables.clone()).is_err(), "{variables}");
    }
    for variables in [
        json!({ "input": { "title": "Fix it" } }),
        json!({ "input": { "teamId": "t", "title": " " } }),
        json!({ "input": { "teamId": "t", "title": "Fix it", "createAsUser": "Sam" } }),
    ] {
        assert!(need(CREATE, variables.clone()).is_err(), "{variables}");
    }
    let empty = json!({ "input": { "issueId": "APP-12", "body": "" } });
    assert!(need(COMMENT, empty).is_err());
}

fn update(id: &str) -> Value {
    json!({ "id": id, "request": { "account": "linear", "path": "/graphql", "body": {
        "query": UPDATE, "variables": { "id": "APP-12", "input": { "priority": 2 } },
    } } })
}

/// Signed in to Linear and Fastmail.
fn connected() -> Rig {
    let mut rig = signed_in();
    let message = json!({ "id": "linear", "account": "linear", "token": "lin_api_a_key" });
    rig.say("shell", message);
    assert_eq!(rig.reply("shell", "linear")["login"], "alex@example.com");
    rig
}

#[test]
fn our_app_is_asked_about_once_and_then_changes_what_is_clicked() {
    let mut rig = connected();
    rig.say("linear#shown", update("a"));
    let (ask, party, kind) = rig.asks().remove(0);
    assert_eq!((party.as_str(), kind.as_str()), ("linear", "access"));
    rig.say("shell", json!({ "answer": ask, "allow": true }));
    // Asked before it was allowed: that yes was not for the change.
    let (ask, _, kind) = rig.asks().remove(0);
    assert_eq!(kind, "change");
    rig.say("shell", json!({ "answer": ask, "allow": true }));
    assert_eq!(rig.reply("linear#shown", "a")["ok"], true);
    rig.say("linear#shown", update("b"));
    assert_eq!(rig.reply("linear#shown", "b")["ok"], true);
    assert!(rig.asks().is_empty());
}

#[test]
fn any_other_party_is_asked_about_each_change() {
    let mut rig = connected();
    for party in ["linear", "window-1"] {
        rig.say("shell", json!({ "allow": party, "account": "linear" }));
        rig.say(party, update("a"));
        let (ask, asked, kind) = rig.asks().remove(0);
        assert_eq!((asked.as_str(), kind.as_str()), (party, "change"));
        rig.say("shell", json!({ "answer": ask, "allow": false }));
        assert_eq!(rig.reply(party, "a")["ok"], false);
    }
    // A copy of it that another mod mounts is not the app the shell shows.
    for from in ["linear#other", "evil/linear#shown"] {
        rig.say(from, update("b"));
        assert!(
            rig.asks().iter().all(|(_, party, _)| party != "linear"),
            "{from}"
        );
    }
}

#[test]
fn a_click_is_no_yes_where_a_change_can_not_be_undone() {
    let mut rig = connected();
    rig.say("shell", json!({ "allow": "linear", "account": "fastmail" }));
    rig.say("linear#shown", send("mail"));
    assert_eq!(rig.asks().remove(0).2, "change");
}

/// What has to be read before it is allowed is held to a length. What the user
/// wrote in our own app is not asked about, so it is not.
#[test]
fn only_what_is_asked_about_has_to_be_short_enough_to_read() {
    let mut rig = connected();
    let long = |id: &str| {
        let input = json!({ "issueId": "APP-12", "body": "x".repeat(MAX_SHOWN) });
        json!({ "id": id, "request": { "account": "linear", "path": "/graphql", "body": {
            "query": COMMENT, "variables": { "input": input },
        } } })
    };
    // Not allowed yet: the change would be asked about after the access.
    rig.say("linear#shown", long("early"));
    assert_eq!(rig.reply("linear#shown", "early")["ok"], false);
    for party in ["linear", "window-1"] {
        rig.say("shell", json!({ "allow": party, "account": "linear" }));
        rig.say(party, long("a"));
        assert_eq!(rig.reply(party, "a")["ok"], false, "{party}");
    }
    rig.say("linear#shown", long("b"));
    assert_eq!(rig.reply("linear#shown", "b")["ok"], true);
    assert!(rig.asks().is_empty());
}
