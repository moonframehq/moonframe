//! Jobs of plugins: their times, their runs, and whose they are.
use {
    super::*,
    crate::plugin_jobs::{
        MAX_DELETED, MAX_LIVE, MAX_ROWS, MAX_THEIRS, RETRY_AFTER, RUN_SECONDS, RUNS_KEPT,
    },
};

fn every(name: &str, seconds: i64) -> V {
    json!({"plugin":"weather","mod":"weather","name":name,
        "trigger":{"kind":"every","seconds":seconds},"missed":"latest","data":{"city":"Paris"}})
}

fn ask(db: &Connection, now: i64, op: &str, a: &V) -> Result<V> {
    at(db, now).admin(op, a)
}

fn allow(db: &Connection, now: i64, plugins: &[&str]) -> Result<V> {
    ask(
        db,
        now,
        "jobs_roster",
        &json!({"plugins":plugins,"reopen":true}),
    )
}

fn taken(db: &Connection, now: i64) -> Result<Vec<V>> {
    let mut reply = ask(db, now, "jobs_take", &json!({}))?;
    Ok(serde_json::from_value(reply["runs"].take())?)
}

fn end(run: &V, ok: bool) -> V {
    json!({"plugin":run["plugin"],"mod":run["mod"],"run":run["run"],"ok":ok,
        "attempt":run["attempt"],"error":"offline"})
}

fn control(action: &str, name: &str) -> V {
    json!({"plugin":"weather","mod":"weather","name":name,"action":action})
}

fn code<T>(result: Result<T>) -> String {
    result.err().map(|e| e.to_string()).unwrap_or_default()
}

fn memory() -> Result<Connection> {
    store::open(Path::new(":memory:"))
}

#[test]
fn times_missed_while_the_app_was_closed_come_once_after_a_restart() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("state");
    let mut db = store::open(&path)?;
    allow(&db, NOW, &["weather"])?;
    let made = ask(&db, NOW, "jobs_schedule", &every("sync", 3600))?;
    assert_eq!(made["wake"], NOW + 3600);
    // The service has no timer of its own for it.
    assert_eq!(store::advance(&mut db, NOW + 4 * 3600)?, None);
    drop(db);

    let now = NOW + 4 * 3600 + 120;
    let db = store::open(&path)?;
    allow(&db, now, &["weather"])?;
    let runs = taken(&db, now)?;
    assert_eq!(runs.len(), 1);
    let run = &runs[0];
    assert_eq!(run["due"], NOW + 3600);
    assert_eq!(run["late"], 3 * 3600 + 120);
    assert_eq!(
        (&run["attempt"], &run["data"]["city"]),
        (&json!(1), &json!("Paris"))
    );
    assert!(taken(&db, now)?.is_empty());
    let reply = ask(&db, now, "jobs_end", &end(run, true))?;
    assert_eq!(reply["wake"], NOW + 5 * 3600);
    // On time, it is not late.
    assert!(taken(&db, NOW + 5 * 3600)?[0]["late"].is_null());
    Ok(())
}

#[test]
fn a_run_missed_by_a_minute_is_skipped_if_the_job_says_so() -> Result<()> {
    let db = memory()?;
    let mut job = every("sync", 3600);
    job["missed"] = json!("skip");
    ask(&db, NOW, "jobs_schedule", &job)?;
    assert!(taken(&db, NOW + 3660)?.is_empty());
    assert_eq!(taken(&db, NOW + 7200)?.len(), 1);
    Ok(())
}

#[test]
fn unchanged_it_keeps_its_times_and_only_new_times_start_over() -> Result<()> {
    let db = memory()?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 3600))?;
    let again = ask(&db, NOW + 1800, "jobs_schedule", &every("sync", 3600))?;
    assert_eq!(
        (&again["changed"], &again["next"]),
        (&json!(false), &json!(NOW + 3600))
    );
    let mut data = every("sync", 3600);
    data["data"] = json!({"city":"Rome"});
    let other = ask(&db, NOW + 1800, "jobs_schedule", &data)?;
    assert_eq!(
        (&other["changed"], &other["next"]),
        (&json!(true), &json!(NOW + 3600))
    );
    assert_eq!(taken(&db, NOW + 3600)?[0]["data"]["city"], "Rome");
    data["trigger"]["seconds"] = json!(7200);
    let slower = ask(&db, NOW + 3600, "jobs_schedule", &data)?;
    assert_eq!(slower["next"], NOW + 3 * 3600);
    Ok(())
}

/// Else an attempt at the old time would come with the new one's `data`.
#[test]
fn a_new_time_leaves_no_attempt_of_the_old_one() -> Result<()> {
    let state = |db: &Connection, now: i64| -> Result<V> {
        let mut jobs = ask(db, now, "jobs_list", &json!({}))?;
        Ok(jobs["jobs"][0]["runs"][0]["state"].take())
    };
    let now = NOW + 3600;
    let retry = now + RETRY_AFTER[0];
    // It failed before the plugin asked for another time.
    let db = memory()?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 3600))?;
    let run = taken(&db, now)?.remove(0);
    ask(&db, now, "jobs_end", &end(&run, false))?;
    // New data alone leaves the attempt.
    let mut job = every("sync", 3600);
    job["data"] = json!("Rome");
    ask(&db, now, "jobs_schedule", &job)?;
    assert_eq!(state(&db, now)?, "waiting");
    let week = 7 * 86400;
    let reply = ask(&db, now, "jobs_schedule", &every("sync", week))?;
    assert_eq!(
        (state(&db, now)?, &reply["wake"]),
        (json!("failed"), &json!(now + week))
    );
    assert!(taken(&db, retry)?.is_empty());
    assert_eq!(taken(&db, now + week)?[0]["attempt"], 1);

    // It asks during the run, which may still end well, or not, or never.
    for ending in ["done", "failed", "late", "quit"] {
        let db = memory()?;
        allow(&db, NOW, &["weather"])?;
        ask(&db, NOW, "jobs_schedule", &every("sync", 3600))?;
        let run = taken(&db, now)?.remove(0);
        ask(&db, now, "jobs_schedule", &every("sync", week))?;
        match ending {
            "late" => assert!(taken(&db, now + RUN_SECONDS)?.is_empty()),
            "quit" => drop(allow(&db, now, &["weather"])?),
            ending => drop(ask(&db, now, "jobs_end", &end(&run, ending == "done"))?),
        }
        let expected = if ending == "done" {
            "done"
        } else {
            "failed"
        };
        assert_eq!(state(&db, now)?, expected, "{ending}");
        assert!(
            taken(&db, now + RUN_SECONDS + RETRY_AFTER[0])?.is_empty(),
            "{ending}"
        );
        assert_eq!(taken(&db, now + week)?.len(), 1, "{ending}");
    }
    Ok(())
}

#[test]
fn a_failed_run_is_tried_again_later_each_time_then_given_up() -> Result<()> {
    let db = memory()?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 86400))?;
    let mut now = NOW + 86400;
    let first = taken(&db, now)?.remove(0);
    let mut run = first.clone();
    for (n, after) in RETRY_AFTER.iter().enumerate() {
        // One fails, the next never ends: both count.
        if n % 2 == 0 {
            let reply = ask(&db, now, "jobs_end", &end(&run, false))?;
            assert_eq!(reply["wake"], now + after);
        } else {
            now += RUN_SECONDS;
            assert!(taken(&db, now)?.is_empty());
        }
        assert!(taken(&db, now + after - 1)?.is_empty());
        now += after;
        run = taken(&db, now)?.remove(0);
        assert_eq!((&run["run"], &run["due"]), (&first["run"], &first["due"]));
        assert_eq!(run["attempt"], n + 2);
    }
    ask(&db, now, "jobs_end", &end(&run, false))?;
    assert!(taken(&db, now + 3600)?.is_empty());
    let jobs = ask(&db, now, "jobs_list", &json!({}))?;
    let last = &jobs["jobs"][0]["runs"][0];
    assert_eq!(
        (&last["state"], &last["error"]),
        (&json!("failed"), &json!("offline"))
    );
    // The job itself goes on.
    let next = taken(&db, NOW + 2 * 86400)?;
    assert_eq!((next.len(), &next[0]["attempt"]), (1, &json!(1)));
    Ok(())
}

#[test]
fn an_attempt_that_fails_late_does_not_end_the_next() -> Result<()> {
    let db = memory()?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 86400))?;
    let first = taken(&db, NOW + 86400)?.remove(0);
    // Too slow: another attempt comes, and works on it.
    let late = NOW + 86400 + RUN_SECONDS;
    assert!(taken(&db, late)?.is_empty());
    let now = late + RETRY_AFTER[0];
    let second = taken(&db, now)?.remove(0);
    assert_eq!(
        (&second["run"], &second["attempt"]),
        (&first["run"], &json!(2))
    );
    let state = || -> Result<V> {
        let mut jobs = ask(&db, now, "jobs_list", &json!({}))?;
        Ok(jobs["jobs"][0]["runs"][0]["state"].take())
    };
    ask(&db, now, "jobs_end", &end(&first, false))?;
    assert_eq!(state()?, "running");
    let mut unsaid = end(&second, false);
    unsaid["attempt"] = V::Null;
    assert_eq!(code(ask(&db, now, "jobs_end", &unsaid)), "invalid");
    ask(&db, now, "jobs_end", &end(&second, false))?;
    assert_eq!(state()?, "waiting");
    // Done late is done all the same.
    ask(&db, now, "jobs_end", &end(&first, true))?;
    assert_eq!(state()?, "done");
    Ok(())
}

#[test]
fn a_run_the_app_was_closed_on_comes_again_at_the_next_launch() -> Result<()> {
    let db = memory()?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 3600))?;
    let run = taken(&db, NOW + 3600)?.remove(0);
    allow(&db, NOW + 3610, &["weather"])?;
    let again = taken(&db, NOW + 3610)?.remove(0);
    assert_eq!((&again["run"], &again["attempt"]), (&run["run"], &json!(2)));
    ask(&db, NOW + 3611, "jobs_end", &end(&again, true))?;
    // Said twice, as when the first answer was lost.
    ask(&db, NOW + 3612, "jobs_end", &end(&again, true))?;
    assert!(taken(&db, NOW + 3700)?.is_empty());
    Ok(())
}

#[test]
fn quitting_during_each_attempt_gives_a_run_no_more_of_them() -> Result<()> {
    let db = memory()?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 86400))?;
    let mut now = NOW + 86400;
    for attempt in 1..=RETRY_AFTER.len() + 1 {
        assert_eq!(taken(&db, now)?[0]["attempt"], attempt);
        now += 10;
        allow(&db, now, &["weather"])?;
    }
    assert!(taken(&db, now)?.is_empty());
    let jobs = ask(&db, now, "jobs_list", &json!({}))?;
    let last = &jobs["jobs"][0]["runs"][0];
    assert_eq!(last["state"], "failed");
    assert!(text(last, "error").contains("quit"), "{last}");
    assert_eq!(jobs["wake"], NOW + 2 * 86400);
    Ok(())
}

#[test]
fn runs_that_never_end_are_not_kept_forever() -> Result<()> {
    let db = memory()?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 60))?;
    let kept = || {
        db.query_row("SELECT count(*) FROM plugin_runs", [], |r| {
            r.get::<_, i64>(0)
        })
    };
    let mut now = NOW + 60;
    // No answer ever comes: each run is given up after its last attempt.
    for _ in 0..RUNS_KEPT + 5 {
        for attempt in 1..=RETRY_AFTER.len() + 1 {
            assert_eq!(taken(&db, now)?[0]["attempt"], attempt);
            now += RUN_SECONDS;
            if let Some(after) = RETRY_AFTER.get(attempt - 1) {
                assert!(taken(&db, now)?.is_empty());
                now += after;
            }
        }
        assert!(kept()? <= RUNS_KEPT);
    }
    assert_eq!(kept()?, RUNS_KEPT);
    Ok(())
}

/// As a message's are counted (`moonframe_providers::from_json`).
fn values(v: &V) -> usize {
    1 + match v {
        V::Array(items) => items.iter().map(values).sum(),
        V::Object(fields) => fields.values().map(values).sum(),
        _ => 0,
    }
}

#[test]
fn every_job_that_may_run_is_shown_to_the_user() -> Result<()> {
    let db = memory()?;
    let job = |n: i64| {
        let mut job = every(&format!("job-{n}"), 60);
        job["plugin"] = json!(format!("plugin-{}", n / MAX_THEIRS));
        job["mod"] = json!(format!("mod-{}", n % 2));
        let days = json!(["mon", "tue", "wed", "thu", "fri", "sat"]);
        job["trigger"] = json!({"kind":"calendar","time":"09:00","zone":"UTC","days":days});
        job
    };
    // Over already, and older: it makes room.
    let mut once = every("once", 60);
    once["trigger"] = json!({"kind":"at","at":timestamp(NOW)});
    ask(&db, NOW, "jobs_schedule", &once)?;
    assert_eq!(taken(&db, NOW)?.len(), 1);
    let shown = |now| -> Result<V> { Ok(ask(&db, now, "jobs_list", &json!({}))?["jobs"].take()) };
    // Its run is not: it is shown, and counts.
    for n in 0..MAX_LIVE - 1 {
        ask(&db, NOW, "jobs_schedule", &job(n))?;
    }
    let refused = |n| code(ask(&db, NOW, "jobs_schedule", &job(n)));
    assert_eq!(refused(MAX_LIVE - 1), "full");
    // Asked for at another time, it is still the same one.
    let mut later = once.clone();
    later["trigger"]["at"] = json!(timestamp(NOW + 50 * 86400));
    assert_eq!(code(ask(&db, NOW, "jobs_schedule", &later)), "");
    ask(&db, NOW, "jobs_control", &control("delete", "once"))?;
    ask(&db, NOW, "jobs_control", &control("allow", "once"))?;
    ask(&db, NOW, "jobs_schedule", &once)?;
    let run = taken(&db, NOW)?.remove(0);
    let named = |jobs: &V, name: &str| {
        (jobs.as_array().into_iter().flatten()).any(|job| job["name"] == name)
    };
    assert!(named(&shown(NOW)?, "once"));
    ask(&db, NOW, "jobs_end", &end(&run, true))?;
    assert_eq!(refused(MAX_LIVE - 1), "");
    // Three runs of each, all given up.
    for day in 1..=16 {
        let now = NOW + day * 86400;
        loop {
            let runs = taken(&db, now)?;
            if runs.is_empty() {
                break;
            }
            for run in &runs {
                let mut end = end(run, false);
                end["error"] = json!("\u{1}é\"".repeat(200));
                ask(&db, now, "jobs_end", &end)?;
            }
        }
    }
    let jobs = shown(NOW + 17 * 86400)?;
    assert_eq!(jobs.as_array().map(Vec::len), Some(MAX_LIVE as usize));
    for n in 0..MAX_LIVE {
        assert!(named(&jobs, &format!("job-{n}")), "job-{n} is not shown");
    }
    assert!(values(&jobs) < 9_900, "{} values", values(&jobs));
    assert!(jobs.to_string().len() < 1_000_000);
    Ok(())
}

#[test]
fn a_job_for_one_time_runs_once_however_often_it_is_asked_for() -> Result<()> {
    let db = memory()?;
    let mut job = every("later", 60);
    job["trigger"] = json!({"kind":"at","at":timestamp(NOW + 100)});
    ask(&db, NOW, "jobs_schedule", &job)?;
    let run = taken(&db, NOW + 100)?.remove(0);
    ask(&db, NOW + 100, "jobs_end", &end(&run, true))?;
    let again = ask(&db, NOW + 200, "jobs_schedule", &job)?;
    assert_eq!(
        (&again["changed"], &again["state"]),
        (&json!(false), &json!("done"))
    );
    assert!(taken(&db, NOW + 300)?.is_empty());
    // Nor with other data, right after its time or long after.
    for (now, city) in [(NOW + 101, "Rome"), (NOW + 9000, "Oslo")] {
        job["data"] = json!({"city":city});
        let other = ask(&db, now, "jobs_schedule", &job)?;
        assert_eq!(
            (&other["changed"], &other["state"]),
            (&json!(true), &json!("done"))
        );
        assert!(taken(&db, now)?.is_empty());
    }
    // A new time is a new job.
    job["trigger"]["at"] = json!(timestamp(NOW + 9100));
    ask(&db, NOW + 9000, "jobs_schedule", &job)?;
    assert_eq!(taken(&db, NOW + 9100)?[0]["data"]["city"], "Oslo");

    job["trigger"]["at"] = json!(timestamp(NOW + 100));
    job["name"] = json!("too-late");
    assert_eq!(code(ask(&db, NOW + 300, "jobs_schedule", &job)), "expired");
    Ok(())
}

#[test]
fn a_plugin_that_is_gone_or_not_allowed_gets_nothing_until_it_is_back() -> Result<()> {
    let db = memory()?;
    allow(&db, NOW, &["weather"])?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 3600))?;
    let run = taken(&db, NOW + 3600)?.remove(0);
    let reply = allow(&db, NOW + 3600, &["notes"])?;
    assert_eq!(reply["wake"], V::Null);
    assert!(taken(&db, NOW + 9000)?.is_empty());
    assert_eq!(
        code(ask(&db, NOW + 9000, "jobs_end", &end(&run, true))),
        "not_found"
    );
    let jobs = ask(&db, NOW + 9000, "jobs_list", &json!({}))?;
    assert_eq!(jobs["jobs"][0]["stopped"], true);
    allow(&db, NOW + 9000, &["weather"])?;
    assert_eq!(taken(&db, NOW + 9000)?.len(), 1);
    // Away for a month, it is forgotten.
    allow(&db, NOW + 9000, &[])?;
    allow(&db, NOW + 9000 + store::RETAIN, &[])?;
    let count = |table: &str| {
        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
            r.get::<_, i64>(0)
        })
    };
    assert_eq!((count("plugin_jobs")?, count("plugin_runs")?), (0, 0));
    Ok(())
}

/// A plugin that was off for a month undoes nothing the user said.
#[test]
fn what_the_user_said_outlasts_a_plugin_that_is_away() -> Result<()> {
    let db = memory()?;
    allow(&db, NOW, &["weather"])?;
    for (name, action) in [("nag", "delete"), ("sync", "pause")] {
        ask(&db, NOW, "jobs_schedule", &every(name, 60))?;
        ask(&db, NOW, "jobs_control", &control(action, name))?;
    }
    let back = NOW + 3 * store::RETAIN;
    for now in [NOW, back] {
        allow(&db, now, &["notes"])?;
    }
    allow(&db, back, &["weather"])?;
    let nag = ask(&db, back, "jobs_schedule", &every("nag", 60));
    assert_eq!(code(nag), "denied");
    let sync = ask(&db, back, "jobs_schedule", &every("sync", 60))?;
    assert_eq!(sync["paused"], true);
    Ok(())
}

/// They take no room from the jobs that may run, nor those from them.
#[test]
fn deleted_jobs_are_listed_apart_and_fit_one_message() -> Result<()> {
    let db = memory()?;
    let job = |n: i64| {
        let mut job = every(&format!("{n:0>64}"), 60);
        job["plugin"] = json!(format!("packages/github.com/ada/plugin-{}", n / 200));
        job["mod"] = json!(format!("mod-{}", n % 200 / 32));
        job
    };
    for n in 0..MAX_DELETED {
        ask(&db, NOW + n, "jobs_schedule", &job(n))?;
        let mut delete = job(n);
        delete["action"] = json!("delete");
        ask(&db, NOW + n, "jobs_control", &delete)?;
    }
    for n in 0..MAX_LIVE {
        let mut job = every(&format!("job-{n}"), 60);
        job["plugin"] = json!(format!("live-{}", n / MAX_THEIRS));
        job["mod"] = json!(format!("mod-{}", n % 2));
        ask(&db, NOW, "jobs_schedule", &job)?;
    }
    let listed = ask(&db, NOW, "jobs_list", &json!({}))?;
    assert_eq!(
        listed["jobs"].as_array().map(Vec::len),
        Some(MAX_LIVE as usize)
    );
    assert_eq!(listed["deleted"], MAX_DELETED);
    let deleted = ask(&db, NOW, "jobs_deleted", &json!({}))?;
    let jobs = deleted["jobs"].as_array().context("no jobs")?;
    assert_eq!(jobs.len(), MAX_DELETED as usize);
    assert_eq!(jobs[0]["name"], job(MAX_DELETED - 1)["name"]);
    assert!(values(&deleted) < 9_900, "{} values", values(&deleted));
    assert!(deleted.to_string().len() < 1_000_000);
    Ok(())
}

#[test]
fn no_plugin_touches_the_job_of_another() -> Result<()> {
    let db = memory()?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 3600))?;
    let run = taken(&db, NOW + 3600)?.remove(0);
    for (key, value) in [("plugin", "notes"), ("mod", "weather-settings")] {
        let mut other = every("sync", 60);
        other[key] = json!(value);
        assert_eq!(ask(&db, NOW, "jobs_cancel", &other)?["changed"], false);
        // Its own of the same name is another job.
        ask(&db, NOW, "jobs_schedule", &other)?;
        let mut ends = end(&run, true);
        ends[key] = json!(value);
        assert_eq!(code(ask(&db, NOW + 3600, "jobs_end", &ends)), "not_found");
    }
    let jobs = ask(&db, NOW, "jobs_list", &json!({}))?;
    let theirs = jobs["jobs"].as_array().context("no jobs")?;
    let weather = theirs
        .iter()
        .find(|j| j["plugin"] == "weather" && j["mod"] == "weather")
        .context("it is gone")?;
    assert_eq!(weather["trigger"]["seconds"], 3600);
    assert_eq!(weather["runs"][0]["state"], "running");
    Ok(())
}

#[test]
fn what_the_user_paused_or_deleted_stays_so() -> Result<()> {
    let db = memory()?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 3600))?;
    ask(&db, NOW, "jobs_control", &control("pause", "sync"))?;
    ask(&db, NOW, "jobs_cancel", &every("sync", 3600))?;
    let again = ask(&db, NOW, "jobs_schedule", &every("sync", 60))?;
    assert_eq!((&again["paused"], &again["wake"]), (&json!(true), &V::Null));
    assert!(taken(&db, NOW + 600)?.is_empty());
    ask(&db, NOW + 600, "jobs_control", &control("resume", "sync"))?;
    assert!(taken(&db, NOW + 601)?.is_empty());
    assert_eq!(taken(&db, NOW + 660)?.len(), 1);

    // Neither another time, nor other data, nor taking it back undoes it.
    ask(&db, NOW, "jobs_control", &control("delete", "sync"))?;
    let mut other = every("sync", 60);
    other["data"] = json!("other");
    for again in [&every("sync", 60), &every("sync", 90), &other] {
        assert_eq!(ask(&db, NOW, "jobs_cancel", again)?["changed"], false);
        assert_eq!(code(ask(&db, NOW, "jobs_schedule", again)), "denied");
    }
    assert!(taken(&db, NOW + 600)?.is_empty());
    let listed = ask(&db, NOW, "jobs_list", &json!({}))?;
    assert_eq!(
        (&listed["jobs"], &listed["deleted"]),
        (&json!([]), &json!(1))
    );
    let deleted = ask(&db, NOW, "jobs_deleted", &json!({}))?;
    assert_eq!(deleted["jobs"][0]["name"], "sync");
    for action in ["pause", "resume"] {
        let refused = ask(&db, NOW, "jobs_control", &control(action, "sync"));
        assert_eq!(code(refused), "invalid");
    }
    // The user allows it again: it goes on by itself.
    ask(&db, NOW, "jobs_control", &control("allow", "sync"))?;
    assert_eq!(taken(&db, NOW + 60)?.len(), 1);
    ask(&db, NOW + 60, "jobs_schedule", &other)?;

    // One whose time has passed may be asked for anew.
    let mut once = every("once", 60);
    once["trigger"] = json!({"kind":"at","at":timestamp(NOW + 10)});
    ask(&db, NOW, "jobs_schedule", &once)?;
    ask(&db, NOW, "jobs_control", &control("delete", "once"))?;
    ask(&db, NOW + 600, "jobs_control", &control("allow", "once"))?;
    once["trigger"]["at"] = json!(timestamp(NOW + 700));
    ask(&db, NOW + 600, "jobs_schedule", &once)?;
    Ok(())
}

/// A plugin brings as many mods as it likes: what it has is bounded together.
#[test]
fn one_plugin_leaves_room_for_the_others() -> Result<()> {
    let db = memory()?;
    let job = |plugin: &str, n: i64| {
        let mut job = every(&format!("job-{n}"), 60);
        job["plugin"] = json!(plugin);
        job["mod"] = json!(format!("mod-{}", n / 32));
        job
    };
    let ask_for = |now, job: &V| code(ask(&db, now, "jobs_schedule", job));
    for n in 0..MAX_THEIRS {
        assert_eq!(ask_for(NOW, &job("greedy", n)), "");
    }
    assert_eq!(ask_for(NOW, &job("greedy", MAX_THEIRS)), "rate_limited");
    assert_eq!(ask_for(NOW, &every("sync", 60)), "");

    // Full, with some of them off: theirs make room, but what the user paused.
    let plugins: Vec<_> = (0..MAX_LIVE / MAX_THEIRS)
        .map(|n| format!("plugin-{n}"))
        .collect();
    let mut asked = MAX_THEIRS + 1;
    for plugin in &plugins {
        for n in 0..MAX_THEIRS {
            if asked < MAX_LIVE {
                assert_eq!(ask_for(NOW, &job(plugin, n)), "");
                asked += 1;
            }
        }
    }
    let late = every("late", 60);
    assert_eq!(ask_for(NOW, &late), "full");
    let mut paused = job("greedy", 0);
    paused["action"] = json!("pause");
    ask(&db, NOW, "jobs_control", &paused)?;
    let mut on: Vec<&str> = plugins.iter().map(String::as_str).collect();
    on.push("weather");
    allow(&db, NOW, &on)?;
    assert_eq!(ask_for(NOW, &late), "");
    let jobs = ask(&db, NOW, "jobs_list", &json!({}))?["jobs"].take();
    let jobs = jobs.as_array().context("no jobs")?;
    assert_eq!(jobs.len(), MAX_LIVE as usize);
    let greedy =
        |name: &str| (jobs.iter()).any(|job| job["plugin"] == "greedy" && job["name"] == name);
    assert_eq!((greedy("job-0"), greedy("job-1")), (true, false));
    Ok(())
}

#[test]
fn jobs_that_are_over_make_room_and_deleted_ones_stay_the_plugin_s_own() -> Result<()> {
    let db = memory()?;
    // Paused, then taken back by the plugin: it is still paused if it returns.
    ask(&db, NOW, "jobs_schedule", &every("nag", 60))?;
    ask(&db, NOW, "jobs_control", &control("pause", "nag"))?;
    ask(&db, NOW, "jobs_cancel", &every("nag", 60))?;
    let once = |n: i64| {
        let mut job = every(&format!("once-{n}"), 60);
        job["trigger"] = json!({"kind":"at","at":timestamp(NOW)});
        job
    };
    let rows = || {
        db.query_row("SELECT count(*) FROM plugin_jobs", [], |r| {
            r.get::<_, i64>(0)
        })
    };
    let run = |n: i64| -> Result<()> {
        ask(&db, NOW, "jobs_schedule", &once(n))?;
        for run in taken(&db, NOW)? {
            ask(&db, NOW, "jobs_end", &end(&run, true))?;
        }
        Ok(())
    };
    for n in 0..MAX_ROWS + 20 {
        run(n)?;
    }
    assert_eq!(rows()?, MAX_ROWS);
    allow(&db, NOW + store::RETAIN - 1, &["weather"])?;
    let nag = ask(&db, NOW, "jobs_schedule", &every("nag", 60))?;
    assert_eq!(nag["paused"], true);
    ask(&db, NOW, "jobs_control", &control("delete", "nag"))?;
    // All deleted by the user: they are remembered, and only its own.
    for n in 21..MAX_ROWS + 20 {
        ask(
            &db,
            NOW,
            "jobs_control",
            &control("delete", &format!("once-{n}")),
        )?;
    }
    assert_eq!(code(run(0)), "rate_limited");
    assert_eq!(code(run(30)), "denied");
    let mut other = every("sync", 60);
    other["plugin"] = json!("notes");
    ask(&db, NOW, "jobs_schedule", &other)?;
    Ok(())
}

#[test]
fn what_a_job_may_be_is_bounded() -> Result<()> {
    let db = memory()?;
    let mut big = every("big", 60);
    big["data"] = json!("x".repeat(20_000));
    let mut unnamed = every("a/b", 60);
    for refused in [&big, &unnamed, &every("fast", 59)] {
        assert_eq!(code(ask(&db, NOW, "jobs_schedule", refused)), "invalid");
    }
    for n in 0..32 {
        ask(&db, NOW, "jobs_schedule", &every(&format!("job-{n}"), 60))?;
    }
    unnamed["name"] = json!("one-more");
    assert_eq!(
        code(ask(&db, NOW, "jobs_schedule", &unnamed)),
        "rate_limited"
    );
    // Changing one of them is not one more.
    ask(&db, NOW, "jobs_schedule", &every("job-3", 120))?;
    assert_eq!(taken(&db, NOW + 60)?.len(), 31);
    Ok(())
}

#[test]
fn agents_have_no_part_in_them_and_their_schedules_lose_nothing() -> Result<()> {
    let mut db = memory()?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 60))?;
    let watch = approve(&at(&db, NOW), "schedule_propose", &reminder())?;
    let usage =
        |db: &Connection| db.query_row("SELECT count(*) FROM records", [], |r| r.get::<_, i64>(0));
    let before = usage(&db)?;
    let events = at(&db, NOW).latest()?;
    for n in 1..=30 {
        let run = taken(&db, NOW + n * 60)?.remove(0);
        ask(&db, NOW + n * 60, "jobs_end", &end(&run, true))?;
    }
    // Not one record (runs, deliveries, a day's wakes) nor event of theirs.
    assert_eq!(usage(&db)?, before);
    assert_eq!(at(&db, NOW).latest()?, events);
    let s = at(&db, NOW + 60);
    let listed = s.call("grant", "", "schedule_list", &json!({}))?;
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["items"][0]["job_id"], watch["job_id"]);
    let mut plan = reminder();
    plan["plan"]["action"] = json!({"id":"plugin.job","version":1,"input":{"name":"sync"}});
    assert_eq!(
        code(s.call("grant", "", "schedule_propose", &plan)),
        "unsupported"
    );
    store::advance(&mut db, NOW + 60)?;
    assert_eq!(at(&db, NOW + 60).rows("run")?.len(), 1);

    // Neither an agent's nor a receiver's connection has the operations.
    let catalog = protocol::Catalog::load()?;
    for name in ["agent", "receiver"] {
        let grant = ask(&db, NOW, "grant", &json!({"role":name}))?;
        let token = text(&grant, "token");
        assert!(protocol::Session::connect(&db, token, Channel::Admin).is_err());
        let mut session = protocol::Session::connect(&db, token, Channel::Mcp)?;
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":
            {"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"t","version":"1"}}});
        session.request(&mut db, &catalog, hello, NOW)?;
        let ready = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        session.request(&mut db, &catalog, ready, NOW)?;
        for op in [
            "jobs_schedule",
            "jobs_take",
            "jobs_control",
            "jobs_list",
            "jobs_roster",
        ] {
            let call = json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
                "params":{"name":op,"arguments":every("sync", 60)}});
            let reply = session
                .request(&mut db, &catalog, call, NOW)?
                .context("no reply")?;
            assert_eq!(reply["error"]["code"], -32602, "{name} {op}");
        }
    }
    Ok(())
}

/// Two copies of the app may run on one profile, and the second to open must
/// not take what the first is doing for given up.
#[test]
fn a_copy_that_opens_leaves_the_runs_of_one_still_there_alone() -> Result<()> {
    let db = memory()?;
    let opens = |app: u32| {
        let roster = json!({"plugins":["weather"],"reopen":true,"app":app});
        ask(&db, NOW + 61, "jobs_roster", &roster)
    };
    let me = std::process::id();
    let mut other = std::process::Command::new("sleep").arg("60").spawn()?;
    opens(other.id())?;
    ask(&db, NOW, "jobs_schedule", &every("sync", 60))?;
    let run = ask(&db, NOW + 60, "jobs_take", &json!({"app":other.id()}))?["runs"][0].take();
    assert_eq!(run["attempt"], 1);

    // It is doing that run: it neither comes again nor ends for it.
    opens(me)?;
    assert!(taken(&db, NOW + 61)?.is_empty());
    let running = &ask(&db, NOW + 61, "jobs_list", &json!({}))?["jobs"][0]["runs"][0];
    assert_eq!(running["state"], "running");

    // It quit: whoever opens next goes on with it.
    other.kill()?;
    other.wait()?;
    opens(me)?;
    let again = ask(&db, NOW + 61, "jobs_take", &json!({"app":me}))?["runs"][0].take();
    assert_eq!((&again["run"], &again["attempt"]), (&run["run"], &json!(2)));
    // As does one that has the number of the one that had it.
    opens(me)?;
    assert_eq!(taken(&db, NOW + 61)?[0]["attempt"], 3);
    Ok(())
}

/// Its only time is over as it begins, but it is not done with.
#[test]
fn a_job_for_once_that_was_cut_short_goes_on_a_month_later() -> Result<()> {
    let db = memory()?;
    allow(&db, NOW, &["weather"])?;
    let mut once = every("once", 60);
    once["trigger"] = json!({"kind":"at","at":timestamp(NOW)});
    ask(&db, NOW, "jobs_schedule", &once)?;
    assert_eq!(taken(&db, NOW)?[0]["attempt"], 1);

    let back = NOW + 2 * store::RETAIN;
    allow(&db, back, &["weather"])?;
    let runs = taken(&db, back)?;
    assert_eq!((runs.len(), &runs[0]["attempt"]), (1, &json!(2)));
    ask(&db, back, "jobs_end", &end(&runs[0], true))?;

    // Now it is.
    allow(&db, back + store::RETAIN, &["weather"])?;
    let left = ask(&db, back + store::RETAIN, "jobs_list", &json!({}))?;
    assert_eq!(left["jobs"], json!([]));
    Ok(())
}
