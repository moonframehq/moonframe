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
        at += next.max(0.01);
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
fn the_date_counts_days_from_1970() {
    let day = |y, m, d| date(NaiveDate::from_ymd_opt(y, m, d).unwrap());
    assert_eq!(day(1970, 1, 2), json!({ "today": "1970-01-02", "day": 1 }));
    assert_eq!(
        day(2026, 12, 24),
        json!({ "today": "2026-12-24", "day": 20811 })
    );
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
