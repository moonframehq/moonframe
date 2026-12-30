use super::*;

fn list(s: &Store<'_>, streams: &[&str]) -> Result<V> {
    s.admin("streams", &json!({"streams":streams}))
}

/// As the host tells of one, of the package it listed.
fn event(s: &Store<'_>, seq: i64, at: i64) -> Result<V> {
    let package = s.package("event:weather/reading")?;
    s.admin(
        "stream",
        &json!({"stream":"weather/reading","package":package,"seq":seq,"at":at,
            "result":{"event":{"seq":seq}}}),
    )
}

fn plan(when: &str) -> V {
    let mut args = reminder();
    args["plan"]["action"] =
        json!({"id":"source.latest","version":1,"input":{"source":"event:weather/reading"}});
    args["plan"]["delivery"]["when"] = json!(when);
    args
}

fn state(db: &Connection, now: i64) -> Result<V> {
    Ok(at(db, now).rows("run")?[0]["state"].clone())
}

#[test]
fn a_burst_is_one_change_that_says_how_many_came() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("state");
    let mut db = store::open(&path)?;
    let s = at(&db, NOW);
    list(&s, &["weather/reading"])?;
    event(&s, 4, NOW)?;
    approve(&s, "schedule_propose", &plan("changed"))?;
    store::advance(&mut db, NOW + 60)?;
    assert_eq!(state(&db, NOW)?, "unchanged");
    for seq in 5..=7 {
        event(&at(&db, NOW), seq, NOW + 61)?;
    }
    // The service starts again, and the host tells it the same once more.
    drop(db);
    let mut db = store::open(&path)?;
    event(&at(&db, NOW), 7, NOW + 61)?;
    store::advance(&mut db, NOW + 120)?;
    assert_eq!(state(&db, NOW)?, "changed");
    let inbox = at(&db, NOW).rows("inbox")?;
    assert_eq!(inbox.len(), 1);
    assert_eq!(
        inbox[0]["result"],
        json!({"event":{"seq":7},"new_events":3})
    );
    event(&at(&db, NOW), 7, NOW + 61)?;
    store::advance(&mut db, NOW + 180)?;
    assert_eq!(state(&db, NOW)?, "unchanged");
    assert_eq!(at(&db, NOW).rows("inbox")?.len(), 1);
    Ok(())
}

#[test]
fn only_listed_streams_can_be_proposed_and_only_watched_ones_are_asked_for() -> Result<()> {
    let db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    assert!(
        s.call("grant", "", "schedule_propose", &plan("changed"))
            .is_err()
    );
    assert!(event(&s, 1, NOW).is_err_and(|e| e.to_string() == "not_found"));
    let names = [
        "weather/reading",
        "weather/other",
        "bad",
        "a/b/c",
        "a/b c",
        "a:b/c:d",
    ];
    assert_eq!(list(&s, &names)?["watched"], json!([]));
    let page = s.call("grant", "", "schedule_actions", &json!({}))?;
    assert_eq!(
        page["streams"],
        json!([{"source":"event:weather/other","plugin":"weather"},
               {"source":"event:weather/reading","plugin":"weather"}])
    );
    let review = s.call("grant", "", "schedule_propose", &plan("changed"))?;
    let asked = review["permissions"].to_string();
    assert!(
        asked.contains("the events weather/reading of the plugin weather"),
        "{asked}"
    );
    assert_eq!(list(&s, &names)?["watched"], json!(["weather/reading"]));
    s.decide(text(&review, "review_id"), false)?;
    assert_eq!(list(&s, &names)?["watched"], json!([]));
    // No other way in: a plain source can't take a stream's name.
    let fake = json!({"id":"event:weather/reading","version":9,"result":{}});
    assert!(s.admin("publish", &fake).is_err());
    Ok(())
}

#[test]
fn a_removed_stream_fails_with_the_reason_and_may_begin_again() -> Result<()> {
    let mut db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    list(&s, &["weather/reading"])?;
    event(&s, 5, NOW)?;
    let job = approve(&s, "schedule_propose", &plan("changed"))?;
    list(&s, &[])?;
    store::advance(&mut db, NOW + 60)?;
    let runs = at(&db, NOW).call(
        "grant",
        "",
        "schedule_runs",
        &json!({"job_id":job["job_id"]}),
    )?;
    let run = &runs["items"][0]["run"];
    assert_eq!(run["state"], "failed");
    let why = text(run, "summary");
    assert!(
        why.contains("weather/reading") && why.contains("plugin weather"),
        "{why}"
    );
    // Back as it was: nothing new. Then removed, and begun again from 1.
    let s = at(&db, NOW);
    list(&s, &["weather/reading"])?;
    event(&s, 5, NOW)?;
    store::advance(&mut db, NOW + 120)?;
    assert_eq!(state(&db, NOW)?, "unchanged");
    event(&at(&db, NOW), 2, NOW + 121)?;
    store::advance(&mut db, NOW + 180)?;
    assert_eq!(state(&db, NOW)?, "changed");
    assert_eq!(at(&db, NOW).rows("inbox")?[0]["result"]["new_events"], 2);
    Ok(())
}

#[test]
fn an_empty_stream_can_be_watched_before_its_first_event() -> Result<()> {
    let mut db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    list(&s, &["weather/reading"])?;
    event(&s, 0, 0)?;
    approve(&s, "schedule_propose", &plan("changed"))?;
    event(&s, 1, NOW)?;
    // What was kept of it is gone. That is no news.
    event(&s, 0, 0)?;
    store::advance(&mut db, NOW + 60)?;
    assert_eq!(at(&db, NOW).rows("inbox")?[0]["result"]["new_events"], 1);
    Ok(())
}

#[test]
fn an_approved_schedule_reads_no_other_plugin_s_events() -> Result<()> {
    let mut db = store::open(Path::new(":memory:"))?;
    let of = |s: &Store<'_>, package: &str| {
        let packages = json!({"weather/reading":package});
        s.admin(
            "streams",
            &json!({"streams":["weather/reading"],"packages":packages}),
        )
    };
    let s = at(&db, NOW);
    of(&s, "packages/ada/weather")?;
    event(&s, 1, NOW)?;
    let review = s.call("grant", "", "schedule_propose", &plan("changed"))?;
    let asked = review["permissions"].to_string();
    assert!(asked.contains("(packages/ada/weather)"), "{asked}");
    // The schema of an agent's answers has no such field.
    let id = json!({"review_id":review["review_id"]});
    let read = s.call("grant", "", "schedule_review", &id)?;
    assert!(review["package"].is_null() && read["package"].is_null());
    let job = s.decide(text(&review, "review_id"), true)?;
    // Proposed for one, and another is there as the user approves.
    let late = s.call("grant", "", "schedule_propose", &plan("changed"))?;

    of(&s, "packages/bob/weather")?;
    // Until it has an event here, there is none: not the other one's.
    assert!(s.find("source", "event:weather/reading")?.is_none());
    event(&s, 0, 0)?;
    let source = s.get("source", "event:weather/reading")?;
    assert_eq!(source["result"]["event"]["seq"], 0);
    event(&s, 2, NOW + 1)?;
    assert_eq!(s.decide(text(&late, "review_id"), true)?["status"], "stale");
    store::advance(&mut db, NOW + 60)?;
    let s = at(&db, NOW + 60);
    assert_eq!(state(&db, NOW)?, "failed");
    assert!(s.rows("inbox")?.is_empty());
    let input = json!({"job_id":job["job_id"]});
    let runs = s.call("grant", "", "schedule_runs", &input)?;
    let why = text(&runs["items"][0]["run"], "summary");
    assert!(why.contains("another plugin"), "{why}");

    // To approve this one, the user is told that it is another.
    let edit = |revision: &V| {
        let mut args = plan("changed");
        args["replace"] = json!({"job_id":job["job_id"],"if_revision":revision});
        args
    };
    let review = s.call("grant", "", "schedule_propose", &edit(&job["revision"]))?;
    let warned = review["warnings"].to_string();
    assert!(warned.contains("another plugin"), "{warned}");
    let kept = s.get("review", text(&review, "review_id"))?;
    assert_eq!(kept["package"], "packages/bob/weather");
    assert!(review["taken_over"].is_null() && kept["taken_over"] == true);

    // The one approved is back.
    of(&s, "packages/ada/weather")?;
    event(&s, 3, NOW + 61)?;
    store::advance(&mut db, NOW + 120)?;
    assert_eq!(at(&db, NOW).rows("inbox")?.len(), 1);
    Ok(())
}

/// Named to come first, a plugin's many streams leave those of others.
#[test]
fn one_plugin_s_streams_do_not_push_out_the_others() -> Result<()> {
    let db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    let mut packages = serde_json::Map::new();
    packages.insert("weather/reading".into(), json!("packages/weather"));
    let greedy = |n: usize| format!("aaa-{}/s{n:04}", n / 32);
    for n in 0..1100 {
        packages.insert(greedy(n), json!("packages/greedy"));
    }
    let tell = |packages: &serde_json::Map<String, V>| {
        let streams: Vec<_> = packages.keys().collect();
        s.admin("streams", &json!({"streams":streams,"packages":packages}))
    };
    tell(&packages)?;
    assert!(s.has_stream("weather/reading")?);
    assert!(s.has_stream(&greedy(0))? && !s.has_stream(&greedy(1000))?);
    // One a schedule watches stays, however many of its plugin come before it.
    packages.insert("weather/a".into(), json!("packages/weather"));
    event(&s, 1, NOW)?;
    approve(&s, "schedule_propose", &plan("changed"))?;
    for n in 0..100 {
        packages.insert(format!("weather/b{n:03}"), json!("packages/weather"));
    }
    assert_eq!(tell(&packages)?["watched"], json!(["weather/reading"]));
    assert!(s.has_stream("weather/reading")?);
    Ok(())
}

/// Two copies of the app share the service, and each may have another package
/// of one name: what one read is not to pass for what the other listed.
#[test]
fn an_event_of_another_package_than_the_listed_one_is_refused() -> Result<()> {
    let db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    let lists = |package: &str| {
        let streams = json!({"streams":["weather/reading"],"packages":{"weather/reading":package}});
        s.admin("streams", &streams)
    };
    let tells = |package: V, seq: i64| {
        let told = json!({"stream":"weather/reading","package":package,"seq":seq,"at":NOW,
            "result":{"event":{"seq":seq}}});
        s.admin("stream", &told)
    };
    lists("a")?;
    assert_eq!(tells(json!("a"), 1)?["version"], 2);
    // The other copy says its own, as this one is about to tell of an event.
    lists("b")?;
    for package in [json!("a"), json!(""), V::Null] {
        assert_eq!(tells(package, 2)?, json!({"refused":true}));
    }
    assert!(s.find("source", "event:weather/reading")?.is_none());
    assert!(tells(json!("b"), 3)?["refused"].is_null());
    // Nor does one of a package pass for the app's own.
    list(&s, &["weather/reading"])?;
    assert_eq!(tells(json!("b"), 4)?, json!({"refused":true}));
    assert!(tells(json!(""), 4)?["refused"].is_null());
    Ok(())
}
