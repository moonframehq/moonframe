use super::*;

const NOW: i64 = 1800000000;

fn at(db: &Connection, now: i64) -> Store<'_> {
    Store {
        db,
        scope: "a",
        now,
    }
}

fn reminder() -> V {
    json!({"request_id":id(),"plan":{"title":"Repeat","trigger":{"kind":"every","seconds":60},
           "action":{"id":"reminder","version":1,"input":{"message":"Time"}},
           "delivery":{"kind":"notify","when":"success"}}})
}

fn approve(s: &Store<'_>, op: &str, args: &V) -> Result<V> {
    let r = s.call("grant", "", op, args)?;
    s.decide(text(&r, "review_id"), true)
}

#[test]
fn late_run_coalesces_after_reopen_and_preserves_anchor() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("state");
    let db = store::open(&path)?;
    let job = approve(&at(&db, NOW), "schedule_propose", &reminder())?;
    drop(db);
    let mut db = store::open(&path)?;
    assert_eq!(store::advance(&mut db, NOW + 305)?, Some(NOW + 360));
    store::advance(&mut db, NOW + 305)?;
    let s = at(&db, NOW + 305);
    assert_eq!(s.rows("inbox")?.len(), 1);
    assert_eq!(s.rows("run")?.len(), 1);
    let manual = approve(
        &s,
        "schedule_run_now",
        &json!({"request_id":id(),"job_id":job["job_id"],"if_revision":1}),
    )?;
    assert!(manual["run_id"].is_string());
    assert_eq!(s.get("job", text(&job, "job_id"))?["next"], NOW + 360);
    Ok(())
}

#[test]
fn revisions_and_expiring_reviews() -> Result<()> {
    let mut db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    let draft = s.call("grant", "", "schedule_propose", &reminder())?;
    let args = reminder();
    let job = approve(&s, "schedule_propose", &args)?;
    let mut altered = args.clone();
    altered["plan"]["title"] = json!("Changed");
    assert!(s.call("grant", "", "schedule_propose", &altered).is_err());
    let mut edit = reminder();
    edit["replace"] = json!({"job_id":job["job_id"],"if_revision":1});
    let pending = s.call("grant", "", "schedule_propose", &edit)?;
    let pause = approve(
        &s,
        "schedule_pause",
        &json!({"request_id":id(),"job_id":job["job_id"],"if_revision":1}),
    )?;
    assert_eq!(pause["revision"], 2);
    assert_eq!(
        s.decide(text(&pending, "review_id"), true)?["status"],
        "stale"
    );
    store::advance(&mut db, NOW + 610)?;
    let later = at(&db, NOW + 610);
    assert_eq!(
        later.decide(text(&draft, "review_id"), true)?["status"],
        "expired"
    );
    assert!(later.rows("run")?.is_empty());
    let resume = approve(
        &later,
        "schedule_resume",
        &json!({"request_id":id(),"job_id":job["job_id"],"if_revision":2}),
    )?;
    assert_eq!(resume["revision"], 3);
    let deleted = approve(
        &later,
        "schedule_delete",
        &json!({"request_id":id(),"job_id":job["job_id"],"if_revision":3}),
    )?;
    assert_eq!(deleted["status"], "approved");
    store::advance(&mut db, NOW + 900)?;
    assert!(at(&db, NOW + 900).rows("run")?.is_empty());
    Ok(())
}

#[test]
fn cursors_are_scoped_and_report_compaction() -> Result<()> {
    let mut db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    approve(&s, "schedule_propose", &reminder())?;
    let mut args = json!({"subscription_id":s.stream("g"),"limit":1});
    let page = s.events(&args, "g")?;
    assert_eq!(page["more"], true);
    args["cursor"] = page["cursor"].clone();
    assert!(s.events(&args, "x").is_err());
    assert_eq!(s.events(&args, "g")?["items"][0]["sequence"], 2);
    store::advance(&mut db, NOW + store::RETAIN + 60)?;
    assert_eq!(
        at(&db, NOW + store::RETAIN + 60)
            .events(&args, "g")
            .err()
            .context("expected a compacted cursor")?
            .to_string(),
        "cursor_gap"
    );
    Ok(())
}

#[test]
fn lease_fencing_and_interrupted_wake() -> Result<()> {
    let mut db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    let r = s.receiver(
        "receiver_register",
        &json!({"installation_id":"app","modes":["wake_conversation"],"background":true}),
        "g",
    )?;
    let receiver = &r["receiver_id"];
    let b = s.receiver(
        "receiver_bind",
        &json!({"receiver_id":receiver,"generation":1,"handle":"c","label":"chat"}),
        "g",
    )?;
    let mut args = reminder();
    args["plan"]["delivery"] = json!({"kind":"wake_conversation","when":"success","target":b["binding_id"],"instruction":"wake","mode":"once","expires_in":"1h","limits":{"turns":1,"wall_seconds":30}});
    let review = approve(&s, "schedule_propose", &args)?;
    store::advance(&mut db, NOW + 60)?;
    let s = at(&db, NOW + 60);
    let d = s.rows("delivery")?.pop().context("no delivery")?;
    let key = text(&d, "delivery_id");
    let mut target = json!({"receiver_id":receiver,"delivery_id":key});
    target["lease_id"] = s.receiver("receiver_claim", &target, "g")?["lease_id"].clone();
    store::advance(&mut db, NOW + 91)?;
    let s = at(&db, NOW + 91);
    assert!(s.receiver("receiver_accept", &target, "g").is_err());
    target["lease_id"] = s.receiver("receiver_claim", &target, "g")?["lease_id"].clone();
    s.receiver("receiver_accept", &target, "g")?;
    target["binding_id"] = json!("wrong");
    target["if_revision"] = review["revision"].clone();
    assert!(s.receiver("receiver_authorize", &target, "g").is_err());
    target["binding_id"] = b["binding_id"].clone();
    s.receiver("receiver_authorize", &target, "g")?;
    store::advance(&mut db, NOW + 200)?;
    let s = at(&db, NOW + 200);
    assert_eq!(s.get("delivery", key)?["state"], "unknown");
    assert_eq!(s.admin("holds", &json!({}))?[0]["delivery_id"], key);
    assert!(
        s.admin(
            "release_hold",
            &json!({"binding_id":b["binding_id"],"id":"stale"})
        )
        .is_err()
    );
    s.admin(
        "release_hold",
        &json!({"binding_id":b["binding_id"],"id":key}),
    )?;
    assert_eq!(s.admin("holds", &json!({}))?, json!([]));
    assert!(s.receiver("receiver_claim", &target, "g").is_err());
    assert_eq!(s.rows("run")?.len(), 1);
    Ok(())
}

#[test]
fn duplicate_keys_invalid_and_operator_is_separate() -> Result<()> {
    assert!(wire::parse(br#"{"plan":{"a":1,"a":2}}"#).is_err());
    assert_eq!(wire::parse(b"60.0")?.as_i64(), Some(60));
    let db = store::open(Path::new(":memory:"))?;
    db.execute("INSERT INTO grants VALUES(?,'','admin','')", [digest(
        "owner",
    )])?;
    assert!(protocol::Session::connect(&db, "owner", "mcp").is_err());
    let grant = at(&db, NOW).admin("grant", &json!({"role":"agent"}))?;
    assert!(protocol::Session::connect(&db, text(&grant, "token"), "admin").is_err());
    let mut agent = protocol::Session::connect(&db, text(&grant, "token"), "mcp")?;
    at(&db, NOW).admin("revoke", &json!({"id":grant["grant_id"]}))?;
    assert!(agent.hints(&db).is_err());
    Ok(())
}

#[test]
fn history_pages_and_stable_source_versions() -> Result<()> {
    let db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    let review = approve(&s, "schedule_propose", &reminder())?;
    let mut query = json!({"job_id":review["job_id"],"limit":1});
    let mut runs = vec![];
    for _ in 0..3 {
        let r = approve(
            &s,
            "schedule_run_now",
            &json!({"job_id":review["job_id"],"if_revision":1,"request_id":id()}),
        )?;
        runs.push(r["run_id"].clone());
    }
    while let Some(expected) = runs.pop() {
        let page = s.call("g", "", "schedule_runs", &query)?;
        assert_eq!(page["items"][0]["run"]["run_id"], expected);
        assert_eq!(page["items"][0]["deliveries"][0]["state"], "completed");
        query["cursor"] = page["next_cursor"].clone();
    }
    assert!(query["cursor"].is_null());
    let first = json!({"id":"inbox","version":1,"result":{"count":3}});
    s.admin("publish", &first)?;
    s.admin("withdraw", &first)?;
    assert!(s.admin("publish", &first).is_err());
    s.admin(
        "publish",
        &json!({"id":"inbox","version":2,"result":{"count":4}}),
    )?;
    Ok(())
}

#[test]
fn snapshot_changes_advance_once_even_after_reopening() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("state");
    let input = json!({"id":"feed","result":{"items":["headline"]}});
    let db = store::open(&path)?;
    assert_eq!(at(&db, NOW).admin("snapshot", &input)?["version"], 1);
    drop(db);
    let db = store::open(&path)?;
    let s = at(&db, NOW + 60);
    assert_eq!(s.admin("snapshot", &input)?["version"], 1);
    assert_eq!(
        s.admin("snapshot", &json!({"id":"feed","result":{"items":[]}}))?["version"],
        2
    );
    s.admin("withdraw", &input)?;
    assert_eq!(s.admin("snapshot", &input)?["version"], 3);
    Ok(())
}
