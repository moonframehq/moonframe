use super::*;

// keep-sorted start
mod plugin_events;
mod plugin_jobs;
mod waiting;
// keep-sorted end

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
    let inbox = s.rows("inbox")?;
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0]["job_id"], job["job_id"]);
    assert!(inbox[0]["delivery_id"].is_string());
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
fn closed_reviews_are_recorded_once_without_creating_jobs() -> Result<()> {
    let db = store::open(Path::new(":memory:"))?;
    for (approve, delay, expected) in [(false, 0, "declined"), (true, 600, "expired")] {
        let draft = at(&db, NOW).call("grant", "", "schedule_propose", &reminder())?;
        let id = text(&draft, "review_id");
        let s = at(&db, NOW + delay);
        let before = s.latest()?;
        let decision = s.decide(id, approve)?;
        assert_eq!(decision["status"], expected);
        assert_eq!(s.decide(id, true)?, decision);
        assert_eq!(s.latest()?, before + 1);
        assert!(s.rows("job")?.is_empty());
    }
    Ok(())
}

#[test]
fn resuming_keeps_the_source_baseline_and_a_missing_source_records_a_failure() -> Result<()> {
    let mut db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    let source = json!({"id":"feed","result":{"count":1}});
    s.admin("snapshot", &source)?;
    let mut args = reminder();
    args["plan"]["action"] = json!({"id":"source.latest","version":1,"input":{"source":"feed"}});
    args["plan"]["delivery"]["when"] = json!("changed");
    let job = approve(&s, "schedule_propose", &args)?;
    let target =
        |revision| json!({"request_id":id(),"job_id":job["job_id"],"if_revision":revision});
    approve(&s, "schedule_pause", &target(1))?;
    s.admin("snapshot", &json!({"id":"feed","result":{"count":2}}))?;
    approve(&s, "schedule_resume", &target(2))?;
    store::advance(&mut db, NOW + 60)?;
    let s = at(&db, NOW + 60);
    assert_eq!(s.rows("run")?[0]["state"], "changed");
    assert_eq!(s.rows("inbox")?[0]["result"]["count"], 2);
    s.admin("withdraw", &source)?;
    store::advance(&mut db, NOW + 120)?;
    let s = at(&db, NOW + 120);
    assert_eq!(s.rows("run")?[0]["state"], "failed");
    assert_eq!(s.rows("inbox")?.len(), 1);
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
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("scheduler.sqlite");
    let mut db = store::open(&path)?;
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
    assert_eq!(s.admin("guards", &json!({}))?, json!([]));
    s.receiver("receiver_authorize", &target, "g")?;
    drop(db);
    let mut db = store::open(&path)?;
    assert_eq!(at(&db, NOW + 92).admin("guards", &json!({}))?, json!(["c"]));
    store::advance(&mut db, NOW + 200)?;
    let s = at(&db, NOW + 200);
    assert_eq!(s.get("delivery", key)?["state"], "unknown");
    assert_eq!(s.admin("guards", &json!({}))?, json!(["c"]));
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
    assert_eq!(s.admin("guards", &json!({}))?, json!([]));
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
    assert!(protocol::Session::connect(&db, "owner", Channel::Mcp).is_err());
    let grant = at(&db, NOW).admin("grant", &json!({"role":"agent"}))?;
    assert!(protocol::Session::connect(&db, text(&grant, "token"), Channel::Admin).is_err());
    let mut agent = protocol::Session::connect(&db, text(&grant, "token"), Channel::Mcp)?;
    at(&db, NOW).admin("revoke", &json!({"id":grant["grant_id"]}))?;
    assert!(agent.hints(&db).is_err());
    Ok(())
}

#[test]
fn roles_preserve_stored_names_and_separate_tool_access() -> Result<()> {
    let db = store::open(Path::new(":memory:"))?;
    for (role, name, channel) in [
        (Role::Admin, "admin", Channel::Admin),
        (Role::Agent, "agent", Channel::Mcp),
        (Role::Receiver, "receiver", Channel::Mcp),
    ] {
        let encoded: String = db.query_row("SELECT ?", [role], |row| row.get(0))?;
        let decoded: Role = db.query_row("SELECT ?", [name], |row| row.get(0))?;
        assert_eq!(encoded, name);
        assert_eq!(decoded, role);
        assert_eq!(role.channel(), channel);
        assert_eq!(role.permits("schedule_events"), role != Role::Admin);
        assert_eq!(role.permits("schedule_propose"), role == Role::Agent);
        assert_eq!(role.permits("receiver_authorize"), role == Role::Receiver);
        assert!(!role.permits("approve"));
    }
    Ok(())
}

#[test]
fn reject_unknown_roles_and_invalidate_sessions_when_the_grant_changes() -> Result<()> {
    let db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    for role in ["admin", "Agent", "unknown", ""] {
        assert!(s.admin("grant", &json!({"role":role})).is_err());
    }
    let grant = s.admin("grant", &json!({"role":"receiver"}))?;
    let token = text(&grant, "token");
    let mut session = protocol::Session::connect(&db, token, Channel::Mcp)?;
    db.execute("UPDATE grants SET role='unknown' WHERE token=?", [digest(
        token,
    )])?;
    assert!(session.hints(&db).is_err());
    assert!(protocol::Session::connect(&db, token, Channel::Mcp).is_err());
    assert!(protocol::Session::connect(&db, token, Channel::Admin).is_err());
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
    // A list says when each last ran, and leaves no cursor behind for it.
    let kept = s.rows("cursor")?.len();
    let listed = s.call("g", "", "schedule_list", &json!({}))?;
    assert_eq!(listed["items"][0]["last_at"], timestamp(NOW));
    assert_eq!(s.rows("cursor")?.len(), kept);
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

#[test]
fn replay_capacity_preserves_retries_and_receiver_progress() -> Result<()> {
    let mut db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    let args = reminder();
    let first = s.call("agent", "", "schedule_propose", &args)?;
    for n in 1..store::REQUEST_LIMIT {
        s.put("request", &n.to_string(), &json!({}), Some(NOW + n))?;
    }
    assert_eq!(s.call("agent", "", "schedule_propose", &args)?, first);
    let err = s
        .call("another", "", "schedule_propose", &reminder())
        .err()
        .context("expected rate limit")?;
    assert_eq!(err.to_string(), "rate_limited");
    assert_eq!(s.rows("review")?.len(), 1);
    s.call("agent", "", "schedule_list", &json!({"request_id":id()}))?;
    s.call(
        "host",
        "",
        "receiver_register",
        &json!({"request_id":id(),
        "installation_id":"test","modes":["chat"],"background":false}),
    )?;
    assert_eq!(s.rows("receiver_request")?.len(), 1);
    store::advance(&mut db, NOW + 1)?;
    at(&db, NOW + 1).call("agent", "", "schedule_propose", &reminder())?;
    Ok(())
}

#[test]
fn reordering_fields_preserves_retries_and_filtered_cursors() -> Result<()> {
    let db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    let args = reminder();
    let review = s.call("grant", "", "schedule_propose", &args)?;
    let mut reordered = args.clone();
    let plan = reordered["plan"].as_object_mut().context("missing plan")?;
    let title = plan.remove("title").context("missing title")?;
    plan.insert("title".into(), title);
    assert_eq!(s.call("grant", "", "schedule_propose", &reordered)?, review);
    let first = s.page(
        "grant",
        "schedule_list",
        &json!({"limit":1,"state":"active"}),
        vec![json!(1), json!(2)],
    )?;
    let mut next = json!({"cursor":first["next_cursor"],"state":"active"});
    assert_eq!(
        s.call("grant", "", "schedule_list", &next)?["items"],
        json!([2])
    );
    next["state"] = json!("paused");
    assert!(s.call("grant", "", "schedule_list", &next).is_err());
    Ok(())
}

#[test]
fn snapshot_capacity_expires_without_evicting_live_cursors() -> Result<()> {
    let mut db = store::open(Path::new(":memory:"))?;
    let s = at(&db, NOW);
    let args = json!({"limit":1});
    let page = || s.page("g", "schedule_list", &args, vec![json!(1), json!(2)]);
    let first = page()?;
    for _ in 1..64 {
        page()?;
    }
    assert_eq!(
        page().err().context("expected rate limit")?.to_string(),
        "rate_limited"
    );
    let next = s.call(
        "g",
        "",
        "schedule_list",
        &json!({"cursor":first["next_cursor"]}),
    )?;
    assert_eq!(next["items"], json!([2]));
    s.check_capacity("receiver_page")?;
    store::advance(&mut db, NOW + 300)?;
    at(&db, NOW + 300).check_capacity("page")?;
    Ok(())
}

#[test]
fn migration_preserves_legacy_receiver_keys_and_accounts_for_expiry() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("state");
    let db = Connection::open(&path)?;
    db.execute_batch(include_str!("../migrations/001_initial.sql"))?;
    db.pragma_update(None, "user_version", 1)?;

    // Version 1 stored receiver data alongside agent requests and pages.
    let legacy = at(&db, NOW);
    let args =
        json!({"request_id":"old","installation_id":"test","modes":["chat"],"background":false});
    let response =
        json!({"receiver_id":"r","subscription_id":legacy.stream("host"),"api_version":"1"});
    legacy.put(
        "request",
        &digest("host/receiver_register/old"),
        &json!({"hash":digest(args.to_string()),"response":response}),
        Some(NOW + 31 * 86400),
    )?;
    let filter = json!({"receiver_id":"r","limit":null,"cursor":null});
    let tag = digest(format!("host:receiver_pending:{filter}"));
    legacy.put(
        "page",
        "old",
        &json!({"tag":tag,"items":[1,2]}),
        Some(NOW + 300),
    )?;
    let pending = json!({"receiver_id":"r","limit":1,"cursor":"old.1"});
    drop(db);
    let mut db = store::open(&path)?;
    let s = at(&db, NOW);
    assert_eq!(s.call("host", "", "receiver_register", &args)?, response);
    assert!(s.rows("receiver_request")?.is_empty());
    assert!(s.call("other", "", "receiver_pending", &pending).is_err());
    let next = s.call("host", "", "receiver_pending", &pending)?;
    assert_eq!(next["items"], json!([2]));
    store::advance(&mut db, NOW + 300)?;
    assert!(
        at(&db, NOW + 300)
            .call("host", "", "receiver_pending", &pending)
            .is_err()
    );
    let entries = |db: &Connection| {
        db.query_row(
            "SELECT entries FROM cache_usage WHERE kind='request'",
            [],
            |row| row.get::<_, i64>(0),
        )
    };
    assert_eq!(entries(&db)?, 1);
    store::advance(&mut db, NOW + 31 * 86400)?;
    assert_eq!(entries(&db)?, 0);
    Ok(())
}

/// The job after the plan is approved at `NOW` and the store advances to `after`.
fn job_after(plan: &V, after: i64) -> Result<(V, usize)> {
    let mut db = store::open(Path::new(":memory:"))?;
    let mut args = reminder();
    for (key, value) in plan.as_object().context("no plan")? {
        args["plan"][key] = value.clone();
    }
    approve(&at(&db, NOW), "schedule_propose", &args)?;
    store::advance(&mut db, NOW + after)?;
    let s = at(&db, NOW + after);
    let job = s.rows("job")?.pop().context("no job")?;
    Ok((job, s.rows("run")?.len()))
}

#[test]
fn a_late_run_is_skipped_from_a_minute_on() -> Result<()> {
    let plan = json!({"missed":"skip","trigger":{"kind":"every","seconds":90}});
    for (after, runs, next) in [(149, 1, 180), (150, 0, 180), (270, 0, 360)] {
        let (job, ran) = job_after(&plan, after)?;
        assert_eq!((ran, &job["state"]), (runs, &json!("active")), "{after}");
        assert_eq!(job["next"], NOW + next, "{after}");
    }
    Ok(())
}

#[test]
fn a_one_shot_runs_once_and_is_disarmed() -> Result<()> {
    let once = json!({"trigger":{"kind":"at","at":timestamp(NOW + 90)}});
    let (job, runs) = job_after(&once, 500)?;
    assert_eq!((runs, &job["state"]), (1, &json!("disarmed")));
    assert!(job["next"].is_null());

    let skipped = json!({"missed":"skip","trigger":once["trigger"]});
    let (job, runs) = job_after(&skipped, 500)?;
    assert_eq!((runs, &job["state"]), (0, &json!("disarmed")));
    Ok(())
}

#[test]
fn a_calendar_job_waits_for_its_next_day() -> Result<()> {
    // NOW is Friday 2027-01-15 08:00 UTC, 09:00 in Paris.
    let days = |days: V| json!({"trigger":{"kind":"calendar","zone":"Europe/Paris","time":"09:30","days":days}});
    for (plan, next) in [
        (days(json!("daily")), 1800 + 86400),
        (days(json!(["fri", "mon"])), 1800 + 3 * 86400),
    ] {
        let (job, runs) = job_after(&plan, 1800)?;
        assert_eq!((runs, &job["next"]), (1, &json!(NOW + next)));
    }
    Ok(())
}

#[test]
fn a_job_runs_at_its_last_instant_and_then_expires() -> Result<()> {
    let db = store::open(Path::new(":memory:"))?;
    approve(&at(&db, NOW), "schedule_propose", &reminder())?;
    let mut job = at(&db, NOW).rows("job")?.pop().context("no job")?;
    let key = text(&job, "job_id").to_owned();
    for (expires, now, runs, state) in [
        (60, 60, 1, "active"),
        (90, 90, 0, "expired"),
        (59, 60, 0, "expired"),
    ] {
        job["next"] = json!(
            NOW + if expires == 90 {
                120
            } else {
                60
            }
        );
        job["expires"] = json!(NOW + expires);
        let s = at(&db, NOW + now);
        s.put("job", &key, &job, None)?;
        let before = s.rows("run")?.len();
        s.fire(&key)?;
        assert_eq!(s.rows("run")?.len() - before, runs, "{expires}");
        assert_eq!(s.get("job", &key)?["state"], state, "{expires}");
    }
    Ok(())
}
