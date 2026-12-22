#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::{
        report::{self, Period, Window},
        sample::{Sample, Sampler},
        store::{By, Pending, Store, TOTALS, TRAFFIC, bucket},
        worker::{self, Ask},
    },
    crate::{Provider, sync::Maindata},
    serde_json::{Value, json},
};

const A: &str = "aaaa000000000000000000000000000000000000";
const B: &str = "bbbb000000000000000000000000000000000000";
/// 2026-12-21 12:00:00 UTC, a Monday.
const NOON: i64 = 1_797_854_400;

fn torrent(name: &str, down: i64, up: i64) -> Value {
    json!({
        "name": name, "downloaded": down, "uploaded": up, "category": "tv",
        "tracker": "https://tracker.example.org:443/announce/secretpasskey", "upspeed": up,
    })
}

fn data(torrents: &[(&str, Value)]) -> Maindata {
    let mut data = Maindata::default();
    let map: serde_json::Map<String, Value> = torrents
        .iter()
        .map(|(hash, fields)| ((*hash).to_owned(), fields.clone()))
        .collect();
    data.apply(&json!({ "rid": 1, "full_update": true, "torrents": map }));
    data
}

fn update(data: &mut Maindata, hash: &str, fields: Value) {
    data.apply(&json!({ "rid": 2, "torrents": { hash: fields } }));
}

#[test]
fn a_torrent_counts_from_when_it_is_first_seen() {
    let mut data = data(&[(A, torrent("A", 1000, 5000))]);
    let mut sampler = Sampler::default();
    let first = sampler.sample(&data, NOON, false);
    assert!(first.moved.is_empty(), "what came before is not counted");
    assert_eq!(first.seconds, 0);
    update(
        &mut data,
        A,
        json!({ "downloaded": 1500, "uploaded": 9000 }),
    );
    let second = sampler.sample(&data, NOON + 1, false);
    assert_eq!(second.seconds, 1);
    assert_eq!(second.moved.len(), 1);
    let moved = &second.moved[0];
    assert_eq!((moved.down, moved.up), (500, 4000));
    assert_eq!(moved.category, "tv");
    assert_eq!(
        moved.tracker, "example.org",
        "grouped as the filters group it, passkey gone"
    );
    // Nothing changed: nothing is read.
    assert!(sampler.sample(&data, NOON + 2, false).moved.is_empty());
}

#[test]
fn counters_that_go_back_count_zero_and_start_again() {
    let mut data = data(&[(A, torrent("A", 1000, 5000))]);
    let mut sampler = Sampler::default();
    sampler.sample(&data, NOON, false);
    // The engine restarted with lower counters, or the torrent came back.
    update(&mut data, A, json!({ "downloaded": 10, "uploaded": 20 }));
    assert!(sampler.sample(&data, NOON + 1, false).moved.is_empty());
    update(&mut data, A, json!({ "downloaded": 15, "uploaded": 50 }));
    let moved = &sampler.sample(&data, NOON + 2, false).moved[0];
    assert_eq!((moved.down, moved.up), (5, 30));
}

#[test]
fn a_long_pause_is_a_gap_not_recorded_time() {
    let data = data(&[]);
    let mut sampler = Sampler::default();
    sampler.sample(&data, NOON, false);
    assert_eq!(sampler.sample(&data, NOON + 10, false).seconds, 10);
    assert_eq!(sampler.sample(&data, NOON + 310, false).seconds, 0);
    sampler.pause();
    assert_eq!(sampler.sample(&data, NOON + 320, false).seconds, 0);
    assert_eq!(sampler.sample(&data, NOON + 330, false).seconds, 10);
}

/// What moved while nothing was polled (a reconnect, a long pause) is not
/// credited to the first poll after it, which would draw a spike.
#[test]
fn traffic_across_a_gap_is_not_a_spike() {
    let mut data = data(&[]);
    update(&mut data, A, json!({ "downloaded": 100, "uploaded": 0 }));
    let mut sampler = Sampler::default();
    sampler.sample(&data, NOON, false);
    update(
        &mut data,
        A,
        json!({ "downloaded": 900_000, "uploaded": 0 }),
    );
    assert!(sampler.sample(&data, NOON + 600, false).moved.is_empty());
    update(
        &mut data,
        A,
        json!({ "downloaded": 900_050, "uploaded": 0 }),
    );
    let moved = &sampler.sample(&data, NOON + 610, false).moved[0];
    assert_eq!(moved.down, 50);
}

fn sample(at: i64, held: bool, moved: &[(&str, i64, i64)]) -> Sample {
    Sample {
        at,
        seconds: 1,
        held,
        moved: moved
            .iter()
            .map(|(hash, down, up)| super::sample::Moved {
                hash: (*hash).to_owned(),
                name: format!("name {hash}"),
                category: if *hash == A {
                    "tv".into()
                } else {
                    String::new()
                },
                tracker: "example.org".into(),
                down: *down,
                up: *up,
            })
            .collect(),
    }
}

#[test]
fn every_tier_gets_each_sample_and_old_buckets_go() {
    let mut store = Store::memory();
    let mut pending = Pending::default();
    for second in 0..120 {
        pending.add(&sample(NOON + second, false, &[(A, 10, 100)]), 0);
    }
    store.write(&pending, NOON + 120).unwrap();
    for (tier, _) in TOTALS {
        let cells = store.totals(tier, NOON - 86_400, NOON + 86_400);
        let up: i64 = cells.values().map(|c| c.up).sum();
        let covered: i64 = cells.values().map(|c| c.covered).sum();
        assert_eq!((up, covered), (12_000, 120), "tier {tier}");
    }
    // A day and a half later the 10-second buckets are gone, the minutes
    // still there, and nothing was added for the time between.
    let later = NOON + 36 * 3600;
    store
        .write(
            &Pending {
                totals: [((10, later), Default::default())].into(),
                ..Pending::default()
            },
            later,
        )
        .unwrap();
    assert!(store.totals(10, NOON - 1, NOON + 200).is_empty());
    assert_eq!(store.totals(60, NOON - 1, NOON + 200).len(), 2);
    for (tier, _) in TRAFFIC {
        let kept = store.torrent(tier, NOON - 86_400, NOON + 86_400, A);
        assert_eq!(kept.is_empty(), tier <= 600, "tier {tier}");
    }
    let (totals, traffic) = store.rows();
    assert_eq!(traffic, 3, "the hour, the four hours and the day");
    assert!(totals < 10);
}

/// A torrent moved to another category keeps what it moved before under the
/// category it had then.
#[test]
fn a_new_category_does_not_rewrite_earlier_traffic() {
    let mut store = Store::memory();
    let mut pending = Pending::default();
    let mut first = sample(NOON, false, &[(A, 0, 700)]);
    pending.add(&first, 0);
    store.write(&pending, NOON + 1).unwrap();
    let mut pending = Pending::default();
    first.at = NOON + 5;
    first.moved[0].category = "movies".into();
    first.moved[0].up = 300;
    pending.add(&first, 0);
    store.write(&pending, NOON + 6).unwrap();
    let moved = report::moved(&store, &Pending::default(), 600, NOON - 600, NOON + 600);
    let top = report::top(&moved, By::Category);
    let top = top.as_array().unwrap();
    assert_eq!(top.len(), 2, "{top:?}");
    assert_eq!(
        (top[0]["label"].as_str(), top[0]["up"].as_str()),
        (Some("tv"), Some("700 B"))
    );
    assert_eq!(
        (top[1]["label"].as_str(), top[1]["up"].as_str()),
        (Some("movies"), Some("300 B"))
    );
}

#[test]
fn records_outlive_the_torrent_and_unwritten_samples_show() {
    let mut store = Store::memory();
    let mut written = Pending::default();
    written.add(&sample(NOON, false, &[(A, 0, 700), (B, 50, 300)]), 0);
    store.write(&written, NOON + 1).unwrap();
    let mut pending = Pending::default();
    pending.add(&sample(NOON + 5, false, &[(B, 0, 600)]), 0);
    let moved = report::moved(&store, &pending, 600, NOON - 600, NOON + 600);
    let top = report::top(&moved, By::Torrent);
    let top = top.as_array().unwrap();
    assert_eq!(top[0]["id"], B, "900 up, part of it not written yet");
    assert_eq!(top[0]["up"], "900 B");
    assert_eq!(top[1]["label"], format!("name {A}"));
    let categories = report::top(&moved, By::Category);
    assert_eq!(categories[0]["label"], "Uncategorized");
    assert_eq!(categories[1]["label"], "tv");
}

#[test]
fn gaps_and_holds_are_marked_not_filled() {
    let period = Period::find("30m").unwrap();
    let now = NOON + 1799;
    let window = Window::new(period, now, 0);
    let mut pending = Pending::default();
    // Recorded for the first five minutes, held for the next five, then
    // nothing (the engine was down) until the last minute.
    for second in 0..600 {
        pending.add(
            &sample(window.from + second, second >= 300, &[(A, 0, 1024 * 1024)]),
            0,
        );
    }
    for second in 1740..1800 {
        pending.add(&sample(window.from + second, false, &[]), 0);
    }
    let cells = report::totals(&Store::memory(), &pending, 10, window.from, window.to);
    let points = report::points(&window, &cells);
    assert_eq!(points.len(), 180);
    let chart = report::chart(&window, &points);
    assert_eq!(
        chart["bands"],
        json!([
            { "from": 31, "to": 60, "kind": "held" },
            { "from": 61, "to": 174, "kind": "offline" },
        ])
    );
    // 1 MiB/s reads as 1024 KiB/s: at least ten of a unit, never 1.
    assert_eq!(chart["unit"], " KiB/s");
    assert_eq!(chart["series"][1]["points"][0], 1024.0);
    assert_eq!(chart["max"], 2000.0);
    assert_eq!(chart["titles"].as_array().unwrap().len(), 180);
}

#[test]
fn totals_match_the_engines_counters() {
    let mut data = data(&[(A, torrent("A", 0, 0)), (B, torrent("B", 0, 0))]);
    let mut sampler = Sampler::default();
    let mut store = Store::memory();
    let mut pending = Pending::default();
    pending.add(&sampler.sample(&data, NOON, false), 0);
    let (mut down, mut up) = (0, 0);
    for second in 1..=3600 {
        let (a, b) = (second * 7, second * 13);
        update(&mut data, A, json!({ "downloaded": a, "uploaded": a * 3 }));
        if second % 3 == 0 {
            update(&mut data, B, json!({ "uploaded": b }));
            up = b;
        }
        down = a;
        pending.add(&sampler.sample(&data, NOON + second, false), 0);
        if second % 60 == 0 {
            store.write(&pending, NOON + second).unwrap();
            pending = Pending::default();
        }
    }
    let ask = Ask {
        id: 1,
        period: Period::find("day").unwrap(),
        torrent: None,
        span: None,
    };
    let page = worker::answer(&store, &pending, &ask, NOON + 3600, 0);
    let expected_up = down * 3 + up;
    assert_eq!(page["totals"]["down"], crate::format::size(down));
    assert_eq!(page["totals"]["up"], crate::format::size(expected_up));
    let cells = store.totals(3600, NOON - 1, NOON + 7200);
    assert_eq!(cells.values().map(|c| c.up).sum::<i64>(), expected_up);
    assert_eq!(cells.values().map(|c| c.down).sum::<i64>(), down);
    assert_eq!(page["recorded"], true);
    assert_eq!(page["top"]["trackers"][0]["label"], "example.org");
    let tab = worker::answer(
        &store,
        &pending,
        &Ask {
            torrent: Some(B.into()),
            ..ask
        },
        NOON + 3600,
        0,
    );
    assert_eq!(tab["up"], crate::format::size(up));
    assert_eq!(
        tab["chart"]["series"][0]["points"]
            .as_array()
            .unwrap()
            .len(),
        144
    );
}

#[test]
fn the_week_starts_on_monday_and_the_year_holds_a_year() {
    let mut pending = Pending::default();
    // Monday 14:00 local, two hours east of UTC.
    pending.add(&sample(NOON, false, &[(A, 0, 3 * 1024 * 1024)]), 7200);
    let store = Store::memory();
    let week = report::week(&store, &pending, NOON + 60, 7200);
    assert_eq!(week["columns"][14][0], 4);
    assert_eq!(week["columns"][14][1], 0);
    assert_eq!(week["columns"].as_array().unwrap().len(), 24);
    let year = report::year(&store, &pending, NOON + 60, 7200);
    let days = year["days"].as_array().unwrap();
    assert_eq!(days.len(), 365);
    assert_eq!(days[364], 3);
    assert_eq!(year["start"], "2025-12-22");
}

#[test]
fn a_span_names_what_moved_in_it() {
    let period = Period::find("30m").unwrap();
    let window = Window::new(period, NOON + 1799, 0);
    let mut pending = Pending::default();
    pending.add(&sample(window.from + 15, false, &[(A, 0, 4096)]), 0);
    pending.add(&sample(window.from + 95, false, &[(B, 0, 2048)]), 0);
    let span = report::span(
        &Store::memory(),
        &pending,
        &window,
        (window.from + 20, window.from),
    );
    assert_eq!(
        (span["from"].as_u64(), span["to"].as_u64()),
        (Some(1), Some(3))
    );
    assert_eq!(span["up"], "4.0 KiB");
    assert_eq!(span["torrents"].as_array().unwrap().len(), 1);
}

#[test]
fn the_csv_has_a_row_a_point() {
    let period = Period::find("30m").unwrap();
    let window = Window::new(period, NOON, 0);
    let csv = report::csv(&window, &vec![Default::default(); 180]);
    assert_eq!(csv.lines().count(), 181);
    assert!(csv.lines().nth(1).unwrap().ends_with(",10,0,0,offline"));
}

#[test]
fn buckets_start_on_the_local_hour_and_day() {
    assert_eq!(bucket(86_400, NOON, 0), NOON - 12 * 3600);
    // 01:00 the next day at UTC+13: that day began an hour ago.
    assert_eq!(bucket(86_400, NOON, 3600 * 13), NOON - 3600);
    assert_eq!(bucket(3600, NOON + 100, 1800), NOON - 1800);
}

#[test]
fn the_page_publishes_only_while_it_shows() {
    let mut provider = Provider::default();
    assert!(provider.stats_page().is_null());
    assert!(provider.receive_stats(&json!({ "page": "statistics", "stats_period": "week" })));
    provider.choice.page = "statistics".into();
    let page = provider.stats_page();
    assert_eq!(page["period"], "week");
    assert_eq!(page["loading"], true);
    // No graph shown yet: a click names no point.
    assert!(provider.receive_stats(&json!({ "stats_pin": 4 })));
    assert_eq!(provider.stats.span, None);
    provider.stats.page =
        json!({ "chart": { "from": NOON, "step": 3600, "titles": vec![""; 168] } });
    assert!(provider.receive_stats(&json!({ "stats_pin": 4 })));
    assert_eq!(provider.stats_page()["pin"], 4);
    assert!(provider.receive_stats(&json!({ "stats_pin": 9 })));
    assert_eq!(
        provider.stats.span,
        Some((NOON + 3 * 3600, NOON + 8 * 3600))
    );
    assert!(provider.stats_page()["pin"].is_null());
    // The graph moves on an hour: the span keeps its times.
    provider.stats.page["chart"]["from"] = json!(NOON + 3600);
    assert_eq!(
        provider.stats.span,
        Some((NOON + 3 * 3600, NOON + 8 * 3600))
    );
    // A point the graph does not have clears the span, and overflows nothing.
    assert!(provider.receive_stats(&json!({ "stats_pin": i64::MAX })));
    assert_eq!((provider.stats.pin, provider.stats.span), (None, None));
    assert!(!provider.receive_stats(&json!({ "page": "torrents" })));
    assert!(provider.stats_speed(A).is_null());
    assert!(crate::gate::open(&json!({ "stats_period": "day" })));
    assert!(!crate::gate::open(
        &json!({ "stats_export": { "path": "/tmp/x.csv" } })
    ));
}

/// The Statistics page and the Speed tab, drawn by Riptide's own views from
/// what the provider publishes.
#[test]
fn riptide_draws_the_page_and_the_tab() {
    use moonframe_core::{AppLayer, Roots, Workspace};
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::bundled(repo.join("app"), vec![], AppLayer {
        path: repo.join("examples/riptide"),
        keep: vec![],
    });
    let mut app = Workspace::open(roots, false);
    let mut store = Store::memory();
    let mut pending = Pending::default();
    for second in 0..900 {
        let held = (300..400).contains(&second);
        pending.add(
            &sample(NOON - 900 + second, held, &[
                (A, 512, 40_000),
                (B, 0, 9_000),
            ]),
            0,
        );
    }
    store.write(&pending, NOON).unwrap();
    let pending = Pending::default();
    let ask = Ask {
        id: 1,
        period: Period::find("30m").unwrap(),
        torrent: None,
        span: Some((NOON - 1600, NOON - 1400)),
    };
    let mut provider = Provider {
        data: data(&[(A, torrent("A", 0, 0))]),
        ..Provider::default()
    };
    provider.stats.page = worker::answer(&store, &pending, &ask, NOON, 0);
    provider.stats.period = Some(ask.period);
    provider.stats.span = ask.span;
    provider.stats.speed = worker::answer(
        &store,
        &pending,
        &Ask {
            torrent: Some(A.into()),
            ..ask.clone()
        },
        NOON,
        0,
    );
    provider.choice.page = "statistics".into();
    provider.choice.selected = Some(A.into());
    provider.choice.tab = "speed".into();
    app.set_host("torrent", provider.changed().unwrap().unwrap());
    assert!(app.problems().is_empty(), "{:?}", app.problems());
    let drawn = |name: &str| format!("{:?}", app.slot(name).and_then(|s| s.view()));
    let page = drawn("statistics");
    for text in [
        "Hours of the week",
        "Uploaded",
        "Not recorded",
        "VPN guard held",
        "name aaaa",
    ] {
        assert!(page.contains(text), "the page shows {text}");
    }
    assert!(
        drawn("details").contains("KiB/s"),
        "the Speed tab draws its graph"
    );
}

#[cfg(unix)]
#[test]
fn export_refuses_what_is_not_a_plain_csv_file() {
    use std::os::unix::fs::PermissionsExt;
    let mode =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let folder = std::env::temp_dir().join(format!("riptide-export-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let target = folder.join("target.txt");
    std::fs::write(&target, "keep").unwrap();
    let link = folder.join("link.csv");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(worker::write_csv(&link, "a,b\n").is_err());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
    let plain = folder.join("out.csv");
    worker::write_csv(&plain, "a,b\n").unwrap();
    assert_eq!(std::fs::read_to_string(&plain).unwrap(), "a,b\n");
    assert_eq!(mode(&plain), 0o600, "a new export is private");
    std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o640)).unwrap();
    worker::write_csv(&plain, "c,d\n").unwrap();
    assert_eq!(mode(&plain), 0o640, "an export keeps the mode it replaces");
    let database = folder.join("stats.sqlite3");
    drop(Store::open(&database).unwrap());
    assert_eq!(mode(&database), 0o600, "the history is private");
    assert!(worker::write_csv(&folder.join("missing/out.csv"), "x").is_err());
    std::fs::remove_dir_all(&folder).unwrap();
}
