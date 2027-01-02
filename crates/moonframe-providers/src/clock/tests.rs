use {
    super::*,
    crate::Event,
    std::{path::Path, time::Instant},
};

const NOW: f64 = 1_800_000_000.0;

fn origin() -> Origin {
    Origin::default()
}

fn started(message: Value) -> (Vec<Timer>, Option<Value>) {
    let mut timers = Vec::new();
    let id = message["start"].clone();
    let answer = start(&mut timers, origin(), "focus", &id, &message, NOW);
    (timers, answer)
}

fn said(news: Vec<(Origin, String, Value)>) -> Vec<Value> {
    news.into_iter().map(|(_, _, value)| value).collect()
}

#[test]
fn a_timer_speaks_each_minute_then_each_second() {
    let (mut timers, answer) = started(json!({ "start": "work", "seconds": 150 }));
    assert_eq!(answer, None);
    let mut at = NOW;
    let mut left = Vec::new();
    while !timers.is_empty() {
        let (news, next) = due(&mut timers, at);
        left.extend(said(news).iter().filter_map(|value| value["left"].as_f64()));
        at += next.unwrap_or(0.0).max(0.01);
    }
    assert_eq!(left[..4], [180.0, 120.0, 60.0, 59.0]);
    assert_eq!(left.last(), Some(&1.0));
    assert!((at - NOW - 150.0).abs() < 61.0);
}

#[test]
fn a_timer_that_ended_meanwhile_says_how_late() {
    let (mut timers, _) = started(json!({ "start": "work", "ends": NOW - 90.0 }));
    let (news, _) = due(&mut timers, NOW);
    assert_eq!(said(news), [
        json!({ "clock": "work", "done": true, "late": 90.0 })
    ]);
    assert!(timers.is_empty());
}

#[test]
fn a_second_start_takes_the_place_of_the_first() {
    let (mut timers, _) = started(json!({ "start": "work", "seconds": 60 }));
    let again = json!({ "start": "work", "seconds": 600 });
    start(&mut timers, origin(), "focus", &json!("work"), &again, NOW);
    assert_eq!(timers.len(), 1);
    assert_eq!(timers[0].ends, NOW + 600.0);
}

#[test]
fn a_mod_stops_only_its_own() {
    let (mut timers, _) = started(json!({ "start": "work", "seconds": 60 }));
    assert_eq!(stop(&mut timers, origin(), "other", "work", NOW), None);
    let stopped = stop(&mut timers, origin(), "focus", "work", NOW + 10.5);
    assert_eq!(
        stopped,
        Some(json!({ "clock": "work", "stopped": true, "left": 50.0 }))
    );
    assert!(timers.is_empty());
}

#[test]
fn a_bad_start_is_refused() {
    for message in [
        json!({ "start": "work" }),
        json!({ "start": "work", "seconds": 0 }),
        json!({ "start": "work", "seconds": 1e9 }),
        json!({ "start": "", "seconds": 5 }),
        json!({ "start": 4, "seconds": 5 }),
    ] {
        let (timers, answer) = started(message.clone());
        assert!(timers.is_empty(), "{message}");
        assert!(answer.unwrap()["error"].is_string(), "{message}");
    }
}

#[test]
fn a_mod_cannot_use_up_the_timers_of_others() {
    let mut timers = Vec::new();
    let mut ask = |owner: &str, id: &str| {
        let message = json!({ "start": id, "seconds": 60 });
        start(&mut timers, origin(), owner, &json!(id), &message, NOW)
    };
    // Its instances and their components count as the mod.
    for index in 0..MAX_TIMERS {
        let owner = ["greedy", "greedy#a", "greedy/dial#b"][index % 3];
        assert_eq!(ask(owner, &format!("t{index}")), None);
    }
    assert!(ask("greedy", "more").unwrap()["error"].is_string());
    assert!(ask("greedy#c", "more").unwrap()["error"].is_string());
    // One it runs already can start over, and others still start theirs.
    assert_eq!(ask("greedy", "t0"), None);
    assert_eq!(ask("focus", "work"), None);
    assert_eq!(ask("acme:greedy", "work"), None);
}

#[test]
fn the_date_counts_days_from_1970() {
    let day = |y, m, d, zone| date(NaiveDate::from_ymd_opt(y, m, d).unwrap(), zone);
    assert_eq!(
        day(1970, 1, 2, 0),
        json!({ "today": "1970-01-02", "day": 1, "zone": 0 })
    );
    assert_eq!(
        day(2026, 12, 24, -18_000),
        json!({ "today": "2026-12-24", "day": 20811, "zone": -18_000 })
    );
}

#[test]
fn it_sleeps_to_midnight_with_no_timer() {
    assert_eq!(due(&mut Vec::new(), NOW).1, None);
    let zone = chrono::FixedOffset::east_opt(2 * 3600).unwrap();
    let evening = zone.with_ymd_and_hms(2026, 12, 23, 22, 30, 0).unwrap();
    assert_eq!(midnight(&evening) - evening.timestamp(), 90 * 60);
    let start = zone.with_ymd_and_hms(2026, 12, 23, 0, 0, 0).unwrap();
    assert_eq!(midnight(&start) - start.timestamp(), 24 * 3600);
}

#[test]
fn the_alarm_rings_at_its_time() {
    let shared = Arc::new(Shared::default());
    let mut alarm = Alarm::default();
    #[allow(clippy::cast_possible_truncation)]
    let at = now() as i64 + 2;
    let longest = alarm.set(&shared, at, now());
    if longest.is_finite() {
        return; // No alarm on this system: it looks each hour.
    }
    let (state, waited) = shared
        .changed
        .wait_timeout_while(shared.lock(), Duration::from_secs(20), |state| {
            !state.changed
        })
        .unwrap();
    assert!(!waited.timed_out() && state.changed, "it never rang");
    #[allow(clippy::cast_precision_loss)]
    let early = at as f64 - now();
    assert!(early < 0.1, "{early} s early");
}

/// Whether `shared` was rung within a time.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn rung(shared: &Shared) -> bool {
    let (state, _) = shared
        .changed
        .wait_timeout_while(shared.lock(), Duration::from_secs(20), |state| {
            !state.changed
        })
        .unwrap();
    state.changed
}

#[cfg(target_os = "macos")]
#[test]
fn a_new_time_zone_rings() {
    // A name of its own: the real one would tell every app here.
    let name = format!("so.moonframe.test.zone.{}", std::process::id());
    let shared = Arc::new(Shared::default());
    let notice = alarm::system::Notice::watch(&shared, &std::ffi::CString::new(&*name).unwrap());
    assert!(notice.is_some());
    let posted = std::process::Command::new("/usr/bin/notifyutil")
        .args(["-p", &name])
        .status();
    assert!(posted.unwrap().success());
    assert!(rung(&shared), "it never rang");
}

#[cfg(target_os = "linux")]
#[test]
fn a_new_time_zone_rings() {
    let folder = tempfile::tempdir().unwrap();
    let shared = Arc::new(Shared::default());
    let watch = alarm::system::Watch::new(&shared, folder.path());
    assert!(watch.is_some());
    std::os::unix::fs::symlink("/usr/share/zoneinfo/UTC", folder.path().join("localtime")).unwrap();
    assert!(rung(&shared), "it never rang");
}

#[test]
fn a_stamp_replies_to_the_requester_without_starting_a_timer() {
    let (tx, rx) = std::sync::mpsc::channel();
    let events = Arc::new(move |event| tx.send(event).unwrap());
    let host = Handle::new("clock", Path::new("."), Data::Nil, events);
    let mut clock = Clock::default();
    let before = now();
    clock.receive(&host, "inbox", Data::map([("stamp", 17.into())]));
    let Event::Sent { to, msg, .. } = rx.try_recv().unwrap() else {
        panic!("expected a reply");
    };
    assert_eq!(to, "inbox");
    assert_eq!(msg.get("stamp"), Some(&17.into()));
    let at = msg.get("at").and_then(Data::as_f64).unwrap();
    assert!((before..=now()).contains(&at));
    assert!(clock.shared.lock().timers.is_empty());
    assert!(!clock.shared.lock().changed);
}

#[test]
fn it_publishes_the_date_and_rings() {
    let seen: Arc<Mutex<Vec<Event>>> = Arc::default();
    let events: crate::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let host = Handle::new("clock", Path::new("."), Data::Nil, events);
    let mut clock = Clock::default();
    clock.start(&host).unwrap();
    let message = from_json(&json!({ "start": "tea", "seconds": 0.2 })).unwrap();
    clock.receive(&host, "focus", message);
    let until = Instant::now() + Duration::from_secs(10);
    let rang = || {
        seen.lock().unwrap().iter().any(|event| {
            matches!(event, Event::Sent { to, msg, .. }
                if to == "focus" && to_json(msg) == json!({ "clock": "tea", "done": true }))
        })
    };
    while !rang() {
        assert!(Instant::now() < until, "it never rang");
        std::thread::sleep(Duration::from_millis(10));
    }
    let days = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|event| matches!(event, Event::Published { .. }))
        .count();
    assert!((1..=2).contains(&days), "{days} dates");
}
