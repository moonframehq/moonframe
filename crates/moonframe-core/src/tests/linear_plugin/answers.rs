//! What Linear answers of another team's issue, too late, or with a no, and
//! what agents are then told.
use super::*;

/// An agent's call, which waits for Linear.
fn read_issue(ws: &mut Workspace, key: &str) -> Asked {
    ws.take_requests();
    let msg = json!({ "tool": "read_issue", "args": { "issue": key }, "call": "c1" });
    tell(ws, BASE, BASE, msg);
    one(ws)
}

/// What the agent was answered since.
fn answered(ws: &mut Workspace) -> Vec<Result<String, String>> {
    (ws.take_requests().into_iter())
        .filter_map(|(from, request)| match request {
            Request::Answer(answer) => {
                assert_eq!((from.as_str(), answer.call.as_str()), (BASE, "c1"));
                Some(answer.told)
            },
            _ => None,
        })
        .collect()
}

fn only(mut all: Vec<Result<String, String>>) -> Result<String, String> {
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

/// An issue of the team `Web`, which has statuses of its own.
fn others() -> Value {
    let mut node = issue("WEB-9", "Header overlaps", "w-qa", 2);
    node["state"] = json!({ "id": "w-qa", "name": "In QA", "type": "started", "color": "#22c55e" });
    node["team"] = json!({ "id": "t2", "name": "Web" });
    node["estimate"] = 3.into();
    node["description"] = "On small screens.".into();
    node
}

#[test]
fn another_teams_issue_shows_its_own_status_and_changes_no_field_of_that_team() {
    let (_user, mut ws) = loaded();
    click(&mut ws, json!({ "open": "WEB-9" }));
    let read = one(&mut ws);
    assert!(read.query.contains("team { id name }"));
    assert!(read.query.contains("state { id name type color }"));
    reply(&mut ws, &read, json!({ "data": { "issue": others() } }));
    let drawn = format!("{:?}", ws.slot(PLUGIN).unwrap().view());
    assert!(drawn.contains("In QA"), "{drawn}");

    let mut pick = |field: &str, id: &str| {
        click(&mut ws, json!({ "pick": field, "of": "WEB-9" }));
        click(&mut ws, json!({ "set": id }));
        asked(&mut ws).len()
    };
    for (field, id) in [
        ("state", "s-done"),
        ("assignee", "u2"),
        ("project", "p1"),
        ("cycle", "c1"),
        ("estimate", "5"),
        ("labels", "l1"),
    ] {
        assert_eq!(pick(field, id), 0, "{field}");
    }
    // These are the same in every team.
    assert_eq!(pick("priority", "1"), 1);
    assert_eq!(pick("due", "2027-01-31"), 1);

    let read = read_issue(&mut ws, "WEB-9");
    reply(&mut ws, &read, json!({ "data": { "issue": others() } }));
    let told = only(answered(&mut ws)).unwrap();
    assert!(told.contains("| In QA |"), "{told}");
    assert!(told.contains("team: Web"), "{told}");
}

/// The user chose another team, whose lists have not come yet.
#[test]
fn an_issue_read_as_the_team_changes_is_still_told() {
    let (_user, mut ws) = loaded();
    let read = read_issue(&mut ws, "WEB-9");
    click(&mut ws, json!({ "menu": "team" }));
    click(&mut ws, json!({ "choose": "t2" }));
    reply(&mut ws, &read, json!({ "data": { "issue": others() } }));
    let told = only(answered(&mut ws)).unwrap();
    assert!(told.contains("| In QA |"), "{told}");
}

#[test]
fn an_agent_that_waits_is_answered_as_the_user_signs_out_or_closes_the_app() {
    let (_user, mut ws) = loaded();
    let read = read_issue(&mut ws, "APP-214");
    told_accounts(&mut ws, "signed_out", false);
    let told = only(answered(&mut ws)).unwrap_err();
    assert!(told.contains("no longer signed in"), "{told}");
    // Linear's own answer comes to nobody.
    let node = issue("APP-214", "Sign-in loops", "s-doing", 1);
    reply(&mut ws, &read, json!({ "data": { "issue": node } }));
    assert!(answered(&mut ws).is_empty());

    let (_user, mut ws) = loaded();
    read_issue(&mut ws, "APP-214");
    ws.send(SHELL, SHELL, data(json!({ "activity": false })));
    let told = only(answered(&mut ws)).unwrap_err();
    assert!(told.contains("closed"), "{told}");
}

#[test]
fn a_problem_of_one_team_is_gone_with_it() {
    let (_user, mut ws) = loaded();
    click(&mut ws, "refresh".into());
    for read in asked(&mut ws) {
        let down = json!({ "errors": [{ "message": "Linear is down" }] });
        reply(&mut ws, &read, down);
    }
    click(&mut ws, json!({ "menu": "team" }));
    click(&mut ws, json!({ "choose": "t2" }));
    let shown = format!("{:?}", ws.slot(PLUGIN).unwrap().view());
    assert!(!shown.contains("Linear is down"), "{shown}");
}

/// What an earlier read said may no longer be so.
#[test]
fn a_failed_read_is_told_as_one() {
    let (_user, mut ws) = loaded();
    let read = read_issue(&mut ws, "APP-214");
    let mut node = issue("APP-214", "Sign-in loops", "s-doing", 1);
    node["description"] = "Old words".into();
    reply(&mut ws, &read, json!({ "data": { "issue": node } }));
    assert!(only(answered(&mut ws)).is_ok());
    let read = read_issue(&mut ws, "APP-214");
    refuse(&mut ws, &read);
    assert_eq!(only(answered(&mut ws)), Err("no".to_owned()));
}

#[test]
fn a_second_proposal_adds_to_the_first() {
    let (_user, mut ws) = loaded();
    let mut propose = |args: Value| {
        let mut all = json!({ "issue": "APP-226" });
        for (key, value) in args.as_object().unwrap() {
            all[key] = value.clone();
        }
        call(&mut ws, "propose", all)
    };
    propose(json!({ "assignee": "theo", "priority": "low" })).unwrap();
    let told = propose(json!({ "priority": "high" })).unwrap();
    assert!(told.contains("assignee, priority"), "{told}");
    assert!(propose(json!({})).unwrap_err().contains("no change"));
    // A wrong one leaves what is there.
    assert!(propose(json!({ "assignee": "Zed" })).is_err());
    click(&mut ws, "apply-all".into());
    let inputs: Vec<Value> = (asked(&mut ws).into_iter())
        .map(|one| one.variables["input"].clone())
        .collect();
    assert_eq!(inputs, [
        json!({ "assigneeId": "u2" }),
        json!({ "priority": 2 })
    ]);

    // Back to how it is: there is nothing left to approve.
    let (_user, mut ws) = loaded();
    let low = json!({ "issue": "APP-226", "priority": "low" });
    call(&mut ws, "propose", low).unwrap();
    let none = json!({ "issue": "APP-226", "priority": "none" });
    assert!(call(&mut ws, "propose", none).is_err());
    assert!(!words(&ws, PLUGIN).contains("An agent proposes"));
}

#[test]
fn a_refused_comment_comes_back_over_the_next() {
    let (_user, mut ws) = loaded();
    click(&mut ws, json!({ "open": "APP-214" }));
    one(&mut ws);
    let write = |ws: &mut Workspace, text: &str| {
        click(ws, json!({ "msg": "comment", "value": text }));
    };
    write(&mut ws, "First");
    click(&mut ws, "say".into());
    let sent = one(&mut ws);
    write(&mut ws, "Second");
    refuse(&mut ws, &sent);
    let comments = state(&ws, PLUGIN, "comments").unwrap();
    assert_eq!(comments.get("APP-214"), Some(&"First\n\nSecond".into()));
}
