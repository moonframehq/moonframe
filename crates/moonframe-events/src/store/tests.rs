#![allow(clippy::unwrap_used)]

use super::*;

const NOW: i64 = 1_800_000_000;

fn open(folder: &tempfile::TempDir) -> Store {
    Store::open(&folder.path().join("events.sqlite"), NOW).unwrap()
}

fn by(owner: &str) -> Publisher<'_> {
    Publisher { owner, package: "" }
}

fn say(store: &mut Store, data: &str, now: i64) -> i64 {
    store
        .publish(by("weather"), "weather/reading", data, None, now)
        .unwrap()
        .seq
}

fn seq(next: &Next) -> i64 {
    match next {
        Next::Tell { event, .. } => event.seq,
        other => panic!("told nothing: {other:?}"),
    }
}

#[test]
fn a_known_key_adds_nothing_even_after_a_restart() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    let add = |store: &mut Store, key| {
        store
            .publish(by("weather"), "weather/reading", "1", Some(key), NOW)
            .unwrap()
    };
    assert_eq!(add(&mut store, "a"), Published {
        seq: 1,
        again: false
    });
    assert_eq!(add(&mut store, "b"), Published {
        seq: 2,
        again: false
    });
    assert_eq!(add(&mut store, "a"), Published {
        seq: 1,
        again: true
    });
    drop(store);
    let mut store = open(&folder);
    assert_eq!(add(&mut store, "a"), Published {
        seq: 1,
        again: true
    });
    assert_eq!(store.latest("weather/reading").unwrap().unwrap().0.seq, 2);
}

#[test]
fn a_stream_keeps_so_many_events_and_tells_how_many_were_missed() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    store
        .follow("dash", "dash", "weather/reading", false, true, NOW)
        .unwrap();
    for _ in 0..MAX_EVENTS + 5 {
        say(&mut store, "1", NOW);
    }
    let Next::Tell { event, missed, .. } = store.next("dash", "weather/reading", NOW).unwrap()
    else {
        panic!("told nothing");
    };
    assert_eq!((event.seq, missed), (6, 5));
    // Told again it still says so; once handled it does not.
    store.ack("dash", "weather/reading", 6).unwrap();
    let Next::Tell { event, missed, .. } = store.next("dash", "weather/reading", NOW).unwrap()
    else {
        panic!("told nothing");
    };
    assert_eq!((event.seq, missed), (7, 0));
    // One that starts later missed nothing.
    let place = store
        .follow("late", "late", "weather/reading", true, true, NOW)
        .unwrap();
    assert_eq!(place.seen, 5);
}

#[test]
fn old_events_go_but_the_newest_stays() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    say(&mut store, "1", NOW);
    say(&mut store, "2", NOW);
    let later = NOW + MAX_AGE + 1;
    assert_eq!(say(&mut store, "3", later), 3);
    let place = store
        .follow("dash", "dash", "weather/reading", true, true, later)
        .unwrap();
    assert_eq!(place.seen, 2);
    assert_eq!(store.latest("weather/reading").unwrap().unwrap().0.seq, 3);
}

#[test]
fn a_stream_keeps_so_many_bytes() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    let big = format!("\"{}\"", "é".repeat(32 * 1000));
    let fit = MAX_BYTES / i64::try_from(big.len()).unwrap();
    for _ in 0..fit + 3 {
        say(&mut store, &big, NOW);
    }
    let count: i64 = store
        .0
        .query_row("SELECT count(*) FROM events", [], |row| row.get(0))
        .unwrap();
    let (noted, real): (i64, i64) = store
        .0
        .query_row(
            "SELECT bytes, (SELECT sum(length(CAST(data AS BLOB))) FROM events) FROM streams",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(count, fit);
    assert_eq!(noted, real);
    assert!(real <= MAX_BYTES);
}

#[test]
fn a_mod_has_so_many_streams_and_an_unused_one_makes_room() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    let add = |store: &mut Store, name: &str, now| {
        store.publish(by("weather"), &format!("weather/{name}"), "1", None, now)
    };
    for n in 0..MAX_STREAMS {
        add(&mut store, &n.to_string(), NOW).unwrap();
    }
    assert!(add(&mut store, "more", NOW).is_err());
    // One of another mod's is not in the way, nor one it has.
    store
        .publish(by("notes"), "notes/saved", "1", None, NOW)
        .unwrap();
    add(&mut store, "0", NOW).unwrap();
    // Followed, a stream stays, however long it says nothing.
    store
        .follow("dash", "dash", "weather/0", false, true, NOW)
        .unwrap();
    add(&mut store, "more", NOW + MAX_AGE + 1).unwrap();
    let streams = store.streams().unwrap();
    for name in ["weather/0", "weather/more", "notes/saved"] {
        assert!(streams.contains_key(name), "{name}");
    }
}

#[test]
fn an_event_never_told_is_not_acknowledged() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    assert!(store.ack("dash", "weather/reading", 1).is_err());
    store
        .follow("dash", "dash", "weather/reading", false, true, NOW)
        .unwrap();
    say(&mut store, "1", NOW);
    say(&mut store, "2", NOW);
    assert_eq!(seq(&store.next("dash", "weather/reading", NOW).unwrap()), 1);
    assert!(store.ack("dash", "weather/reading", 2).is_err());
    store.ack("dash", "weather/reading", 1).unwrap();
    // Again is no error: two windows may both have handled it.
    store.ack("dash", "weather/reading", 1).unwrap();
}

#[test]
fn a_clock_set_back_does_not_hold_an_event() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    store
        .follow("dash", "dash", "weather/reading", false, true, NOW)
        .unwrap();
    say(&mut store, "1", NOW);
    store.next("dash", "weather/reading", NOW).unwrap();
    let before = NOW - 30 * DAY;
    assert_eq!(
        seq(&store.next("dash", "weather/reading", before).unwrap()),
        1
    );
}

#[test]
fn another_package_under_the_name_does_not_get_its_events() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    let add = |store: &mut Store, package, data, key| {
        let by = Publisher {
            owner: "weather",
            package,
        };
        store
            .publish(by, "weather/reading", data, key, NOW)
            .unwrap()
    };
    let (ana, bo) = ("packages/ana/weather", "packages/bo/weather");
    add(&mut store, ana, "1", Some("mon"));
    // An update of the same one keeps them.
    assert!(add(&mut store, ana, "1", Some("mon")).again);
    add(&mut store, ana, "2", None);
    store
        .follow("dash", "dash", "weather/reading", true, true, NOW)
        .unwrap();

    // The same key is another one's: its event is kept.
    let added = add(&mut store, bo, "3", Some("mon"));
    assert_eq!(added, Published {
        seq: 3,
        again: false
    });
    // Who follows hears that there was more.
    let Next::Tell { event, missed, .. } = store.next("dash", "weather/reading", NOW).unwrap()
    else {
        panic!("told nothing");
    };
    assert_eq!((event.seq, missed), (3, 2));
}

/// Set in the second process of the next test.
const CHILD: &str = "MOONFRAME_EVENTS_CHILD";
const EACH: i64 = 100;

/// Does `work` once it gets its turn. Both processes write without a pause,
/// which no app does, and SQLite's turns are not fair: on a slow disk one may
/// wait for longer than the store does.
fn in_turn<T>(mut work: impl FnMut() -> Result<T, String>) -> T {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        match work() {
            Err(error) if error.contains("locked") && Instant::now() < end => {},
            done => return done.unwrap(),
        }
    }
}

/// What each of the two processes does.
fn publish_many(path: &Path, who: &str) {
    let mut store = in_turn(|| Store::open(path, NOW));
    for n in 0..EACH {
        // The same event from both is one.
        for (data, who) in [("1", who), ("2", "both")] {
            let key = format!("{who}-{n}");
            in_turn(|| store.publish(by("weather"), "weather/reading", data, Some(&key), NOW));
        }
    }
}

#[test]
fn two_processes_on_one_store_number_each_event_once() {
    if let Some(path) = std::env::var_os(CHILD) {
        publish_many(Path::new(&path), "child");
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("events.sqlite");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "store::tests::two_processes_on_one_store_number_each_event_once",
            // Says here why it failed.
            "--nocapture",
        ])
        .env(CHILD, &path)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    publish_many(&path, "parent");
    assert!(child.wait().unwrap().success());

    let mut store = Store::open(&path, NOW).unwrap();
    let (count, last): (i64, i64) = store
        .0
        .query_row(
            "SELECT count(*), (SELECT last FROM streams) FROM events",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((count, last), (3 * EACH, 3 * EACH));

    // An event one of them told is not told by the other meanwhile.
    let mut other = Store::open(&path, NOW).unwrap();
    store
        .follow("dash", "dash", "weather/reading", true, true, NOW)
        .unwrap();
    assert_eq!(seq(&store.next("dash", "weather/reading", NOW).unwrap()), 1);
    assert_eq!(
        other.next("dash", "weather/reading", NOW).unwrap(),
        Next::Wait(NOW + FIRST_WAIT)
    );
}

#[test]
fn reading_makes_no_file() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("events.sqlite");
    assert!(Store::peek(&path).unwrap().is_none());
    assert!(!path.exists());
    let mut store = Store::open(&path, NOW).unwrap();
    say(&mut store, "{\"high\":21}", NOW);
    let read = Store::peek(&path).unwrap().unwrap();
    let streams = read.streams().unwrap();
    assert!(streams.keys().eq(["weather/reading"]));
    let (event, _) = read.latest("weather/reading").unwrap().unwrap();
    assert_eq!(event, Event {
        stream: "weather/reading".to_owned(),
        seq: 1,
        by: "weather".to_owned(),
        at: NOW,
        data: serde_json::json!({ "high": 21 }),
    });
}

/// Several apps may start at once on a store that is not there yet.
#[test]
fn a_new_store_opens_from_many_places_at_once() {
    for _ in 0..40 {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("events.sqlite");
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    Store::open(&path, NOW).unwrap();
                });
            }
        });
    }
}

/// It may run for months, and follows only as it starts.
#[test]
fn the_place_of_one_that_is_told_events_is_kept() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("events.sqlite");
    let mut store = Store::open(&path, NOW).unwrap();
    for follower in ["dash", "gone"] {
        store
            .follow(follower, follower, "weather/reading", false, true, NOW)
            .unwrap();
    }
    let later = NOW + PLACE_AGE - DAY;
    say(&mut store, "1", later);
    assert_eq!(
        seq(&store.next("dash", "weather/reading", later).unwrap()),
        1
    );
    store.ack("dash", "weather/reading", 1).unwrap();

    // Another copy of the app opens.
    let now = NOW + PLACE_AGE + DAY;
    let mut other = Store::open(&path, now).unwrap();
    say(&mut other, "2", now);
    assert_eq!(seq(&store.next("dash", "weather/reading", now).unwrap()), 2);
    let gone = store.next("gone", "weather/reading", now).unwrap();
    assert_eq!(gone, Next::Nothing);
}

/// Two copies of the app may have different packages of one name.
#[test]
fn an_event_is_never_kept_beside_one_of_another_package() {
    let folder = tempfile::tempdir().unwrap();
    let (mut one, mut two) = (open(&folder), open(&folder));
    let add = |store: &mut Store, package, data| {
        let by = Publisher {
            owner: "weather",
            package,
        };
        store
            .publish(by, "weather/reading", data, None, NOW)
            .unwrap();
        let (event, from) = store.latest("weather/reading").unwrap().unwrap();
        assert_eq!(
            (from.as_str(), event.data.as_str()),
            (package, Some(package))
        );
        event.seq
    };
    assert_eq!(add(&mut one, "a", "\"a\""), 1);
    assert_eq!(add(&mut two, "b", "\"b\""), 2);
    // The first copy noted its package long ago.
    assert_eq!(add(&mut one, "a", "\"a\""), 3);
    one.follow("dash", "dash", "weather/reading", true, true, NOW)
        .unwrap();
    let told = one.next("dash", "weather/reading", NOW).unwrap();
    assert_eq!(seq(&told), 3);
}

#[test]
fn a_follower_from_before_its_start_was_kept_begins_at_its_place() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("events.sqlite");
    let old = Connection::open(&path).unwrap();
    old.execute_batch(MIGRATIONS[0]).unwrap();
    old.pragma_update(None, "user_version", 1).unwrap();
    old.execute(
        "INSERT INTO follows (follower, stream, owner, seen, at)
         VALUES ('dash', 'weather/reading', 'dash', 5, ?1)",
        [NOW],
    )
    .unwrap();
    drop(old);
    let places = |store: &Store| -> (i64, i64) {
        store
            .0
            .query_row("SELECT start, seen FROM follows", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap()
    };
    assert_eq!(places(&open(&folder)), (5, 5));
    // Once only: its place moves on alone.
    let store = open(&folder);
    store.0.execute("UPDATE follows SET seen = 7", []).unwrap();
    drop(store);
    assert_eq!(places(&open(&folder)), (5, 7));
}

#[test]
fn a_long_event_is_cut_to_what_the_page_can_show() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    let mut told = |letter: &str, many: usize| {
        let seq = say(
            &mut store,
            &serde_json::json!(letter.repeat(many)).to_string(),
            NOW,
        );
        let event = log::opened(&store.0, "weather/reading", seq).unwrap();
        let text = event["text"].as_str().unwrap().to_owned();
        (text.len(), event["cut"].as_bool().unwrap())
    };
    // With its quotes, just what fits.
    assert_eq!(told("a", 16_382), (16_384, false));
    assert_eq!(told("a", 20_000), (16_384, true));
    // In bytes, and never within a letter.
    assert_eq!(told("é", 10_000), (16_383, true));
}

/// An element takes 1 MiB of text at most.
#[test]
fn a_flow_of_too_many_is_cut_and_says_how_many_are_missing() {
    let folder = tempfile::tempdir().unwrap();
    let mut store = open(&folder);
    let now = store
        .0
        .query_row("SELECT unixepoch()", [], |row| row.get(0))
        .unwrap();
    let package = format!("packages/{}", "long/".repeat(200));
    for n in 0..70 {
        let stream = format!("mod-{n}/reading");
        let by = Publisher {
            owner: &format!("mod-{n}"),
            package: &format!("{package}{n}"),
        };
        store.publish(by, &stream, "1", None, now).unwrap();
        for who in 0..5 {
            let follower = format!("mod-{who} ({package}{n})");
            store
                .follow(&follower, &follower, &stream, false, true, now)
                .unwrap();
        }
    }
    let query = Query {
        flow: Some(1),
        ..Query::default()
    };
    let text = store.log(&query).unwrap()["flow"].take();
    let text = text.as_str().unwrap();
    assert!(text.len() < 512 * 1024, "{}", text.len());
    let flow: serde_json::Value = serde_json::from_str(text).unwrap();
    let many = |key: &str| flow[key].as_array().unwrap().len();
    assert_eq!(
        (many("streams"), many("follows"), many("events")),
        (60, 120, 60)
    );
    // Of the followers, only those of the streams that are there.
    assert_eq!(flow["left_out"], serde_json::json!([10, 60 * 5 - 120]));
}
