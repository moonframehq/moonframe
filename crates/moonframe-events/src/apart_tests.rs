//! What must not be taken for one: two sources' events, two accounts' topics,
//! two alerts on one computer, and a failure and its end.

use {
    super::{tests::*, *},
    serde_json::json,
    std::rc::Rc,
};

const HOOK: &[u8] = br#"{ "event_id": "1", "title": "Oven", "state": "down" }"#;

#[test]
fn two_sources_may_number_their_events_alike() {
    let desk = Rc::<Desk>::default();
    let mut app = App::start(&desk, NOW);
    let one = app.add(&json!({ "kind": "webhook", "title": "one" }), NOW);
    let two = app.add(&json!({ "kind": "webhook", "title": "two" }), NOW);
    assert_eq!(app.deliver(&one, &[], HOOK, NOW), 202);
    assert_eq!(app.deliver(&two, &[], HOOK, NOW + 5), 202);
    let count = |app: &App, source: &str| app.console.log.of(source, State::Fire).len();
    assert_eq!((count(&app, &one), count(&app, &two)), (1, 1));
    // Kept apart on disk too, and one goes without the other.
    let mut app = App::start(&desk, NOW + 10);
    app.run(|console| console.remove(&one));
    let app = App::start(&desk, NOW + 20);
    assert_eq!((count(&app, &one), count(&app, &two)), (0, 1));
}

#[test]
fn a_failure_goes_before_the_pass_that_ended_it() {
    let mut log = Log::default();
    log.add(Event::new("fail", 1, State::Fail, "gate"));
    log.add(Event::new("end", 2, State::Ok, "gate"));
    for at in 0..crate::log::MOST as u64 {
        let thing = format!("t{at}");
        log.add(Event::new(
            format!("x:{at}"),
            10 + at,
            State::Fail,
            thing.as_str(),
        ));
    }
    // All the others stand, so these two are all that can go.
    log.add(Event::new("pass", 9, State::Ok, "other"));
    assert_eq!(log.trim(NOW), ["pass", "fail", "end"]);
    log.add(Event::new("fail", 1, State::Fail, "gate"));
    log.add(Event::new("end", 2, State::Ok, "gate"));
    log.remove("x:0");
    assert_eq!(log.trim(NOW), ["fail"]);
    assert!(log.standing(NOW).iter().all(|one| one.thing != "gate"));
}

/// The streams asked for and not cancelled since, each once: their topics and
/// token. One the server itself ended is still among them.
fn streams(app: &App) -> Vec<(String, String)> {
    let asked = app.desk.asked.borrow();
    let ended: Vec<u64> = (asked.iter())
        .filter(|(how, ..)| how == "cancel")
        .filter_map(|(.., args)| args["id"].as_u64())
        .collect();
    let mut open: Vec<(String, String)> = (asked.iter())
        .filter(|(how, id, _)| how == "stream" && !ended.contains(id))
        .map(|(.., args)| {
            let topics = text(args, "url").split('/').nth(3).unwrap_or("").to_owned();
            (topics, text(&args["headers"], "Authorization").to_owned())
        })
        .collect();
    open.sort();
    open.dedup();
    open
}

fn pairs(wanted: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |(topic, pass): &(&str, &str)| ((*topic).to_owned(), (*pass).to_owned());
    wanted.iter().map(owned).collect()
}

#[test]
fn each_account_s_topics_are_read_with_its_own_token() {
    let mut app = App::start(&Rc::default(), NOW);
    let add = |app: &mut App, kind: &str, topic: &str, token: &str| {
        let wanted = json!({ "kind": kind, "topic": topic, "title": topic, "token": token });
        app.add(&wanted, NOW)
    };
    let one = add(&mut app, "ntfy", "a", "t1");
    add(&mut app, "ntfy", "b", "t2");
    add(&mut app, "ntfy", "c", "");
    // Its token is Grafana's own, and nothing for ntfy.
    add(&mut app, "grafana", "d", "graf");
    let wanted = [("a", "Bearer t1"), ("b", "Bearer t2"), ("c,d", "")];
    assert_eq!(streams(&app), pairs(&wanted));
    // One that is refused stops no other.
    let (id, asked) = app.desk.last("stream", "/b/json").unwrap();
    app.told(
        &json!({ "id": id, "tag": asked["tag"], "status": 403, "done": true }),
        NOW,
    );
    let (id, asked) = app.desk.last("stream", "/a/json").unwrap();
    let out = app.told(
        &json!({ "id": id, "tag": asked["tag"], "status": 200, "data": said("m", "a", NOW, "hi").to_string() }),
        NOW,
    );
    assert_eq!(out["lines"][0]["source"], one.as_str());
    let status = |title: &str| {
        let all = out["sources"].as_array().unwrap();
        all.iter().find(|one| one["title"] == title).unwrap()["status"].clone()
    };
    assert_eq!(status("b"), "error");
    assert_ne!(status("a"), "error");
    // A new token is used at once, and taking it away as well.
    app.run(|console| console.token(&one, "t3")).unwrap();
    app.at(NOW + 1);
    assert!(streams(&app).contains(&("a".to_owned(), "Bearer t3".to_owned())));
    app.run(|console| console.token(&one, "")).unwrap();
    app.at(NOW + 2);
    assert_eq!(streams(&app), pairs(&[("a,c,d", ""), ("b", "Bearer t2")]));
}

#[test]
fn a_server_of_the_user_s_own_takes_its_token_for_every_topic() {
    let mut app = App::start(&Rc::default(), NOW);
    for (kind, topic, token) in [("grafana", "d", "graf"), ("ntfy", "a", "t1")] {
        let wanted = json!({ "kind": kind, "topic": topic, "server": "ntfy.home", "token": token });
        app.add(&wanted, NOW);
    }
    assert_eq!(streams(&app), pairs(&[("d,a", "Bearer t1")]));
}

#[test]
fn two_alerts_of_one_computer_are_two() {
    let mut app = App::start(&Rc::default(), NOW);
    let wanted =
        json!({ "kind": "grafana", "topic": "graf", "base": "https://graf.test", "token": "t" });
    app.add(&wanted, NOW);
    let alert = |state: &str, disk: &str| {
        let end = if state == "firing" {
            "0001-01-01T00:00:00Z"
        } else {
            "2026-07-01T07:59:00Z"
        };
        format!(
            "\n{state}\t2026-07-01T07:50:00Z\t{end}\tf{disk}\tl:alertname=Disk used\tl:instance=build-1\tl:job=disks, all\tl:mountpoint={disk}"
        )
    };
    let message = format!(
        "g1\thttps://graf.test/\t2{}{}",
        alert("firing", "/a"),
        alert("firing", "/b")
    );
    let names = |out: &Value| -> Vec<String> {
        let members = out["problems"][0]["members"].as_array().unwrap();
        let mut names: Vec<String> = (members.iter())
            .map(|one| text(one, "name").to_owned())
            .collect();
        names.sort();
        names
    };
    let out = app.ntfy(&said("m1", "graf", NOW, &message), NOW);
    assert_eq!(names(&out), ["build-1 /a", "build-1 /b"]);
    // The records number them otherwise, and are of the same two.
    let change = |id: u64, disk: &str| {
        json!({
            "id": id, "alertName": "Disk used", "newState": "Alerting", "prevState": "Normal", "time": (NOW - 590) * 1000,
            "text": format!("Disk used {{alertname=Disk used, grafana_folder=Home, instance=build-1, job=disks, all, mountpoint={disk}}} - A=1"),
        })
    };
    app.answer(
        "/api/annotations",
        &json!([change(1, "/a"), change(2, "/b")]),
        NOW,
    );
    let firing = json!([{
        "startsAt": "2026-07-01T07:50:00Z", "fingerprint": "other",
        "labels": { "alertname": "Disk used", "grafana_folder": "Home", "instance": "build-1", "job": "disks, all", "mountpoint": "/b" },
    }]);
    app.answer("/v2/alerts", &firing, NOW);
    let message = format!("g1\thttps://graf.test/\t1{}", alert("resolved", "/a"));
    let out = app.ntfy(&said("m2", "graf", NOW, &message), NOW);
    assert_eq!(names(&out), ["build-1 /b"]);
}
