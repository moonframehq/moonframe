//! How long the provider's tick takes on a large library: taking in one
//! `sync/maindata` delta, then preparing the native topic and
//! comparing it with the previous snapshot. Ignored: it only
//! measures. Each size runs 30 ticks after a warm-up; it prints the median
//! and the slowest, in milliseconds, as one JSON line per size.
//!
//! ```sh
//! cargo test --release -p moonframe-torrent bench -- --ignored --nocapture
//! ```
//!
//! The provider runs on its own thread, not the window's: this is its own
//! CPU per tick (one a second), not a frame's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    crate::Provider,
    moonframe_core::{AppLayer, Data, ListWindow, Roots, Workspace},
    serde_json::{Map, Value, json},
    std::time::{Duration, Instant},
};

/// One torrent as qBittorrent's `sync/maindata` sends it.
fn torrent(index: usize, tick: usize) -> Value {
    let states = [
        "uploading",
        "stalledUP",
        "downloading",
        "stoppedUP",
        "queuedDL",
    ];
    let state = states[index % states.len()];
    let category = ["tv", "movies", "linux", ""][index % 4];
    json!({
        "name": format!("Some.Show.S{:02}E{:02}.1080p.WEB-DL.mkv", index % 30, index % 24),
        "size": 1_000_000_000 + index * 7_919,
        "progress": if index % 5 == 2 { 0.5 } else { 1.0 },
        "state": state,
        "dlspeed": if index % 5 == 2 { 2_000_000 + tick } else { 0 },
        "upspeed": (index * 31 + tick) % 500_000,
        "num_seeds": index % 40,
        "num_complete": index % 400,
        "num_leechs": index % 7,
        "num_incomplete": index % 70,
        "ratio": (index % 300) as f64 / 100.0,
        "eta": 8_640_000,
        "category": category,
        "tags": if index.is_multiple_of(3) { "keep" } else { "" },
        "tracker": format!("https://tracker{}.example/announce/0123456789abcdef", index % 6),
        "private": index.is_multiple_of(2),
        "added_on": 1_700_000_000 + index,
        "seeding_time": index * 3_600,
        "has_tracker_error": false,
        "has_other_announce_error": false,
    })
}

/// A full answer with `count` torrents.
pub(crate) fn full(count: usize) -> Value {
    let torrents: Map<String, Value> = (0..count)
        .map(|index| (format!("{index:040x}"), torrent(index, 0)))
        .collect();
    json!({
        "rid": 1,
        "full_update": true,
        "torrents": torrents,
        "categories": { "tv": { "name": "tv" }, "movies": { "name": "movies" }, "linux": { "name": "linux" } },
        "tags": ["keep"],
        "server_state": { "dl_info_speed": 0, "up_info_speed": 0, "dht_nodes": 300, "connection_status": "connected" },
    })
}

/// A delta as qBittorrent sends one a second: the speeds of the torrents
/// moving, here one in ten.
pub(crate) fn delta(count: usize, tick: usize) -> Value {
    let torrents: Map<String, Value> = (0..count)
        .filter(|index| index % 10 == tick % 10)
        .map(|index| {
            (
                format!("{index:040x}"),
                json!({ "upspeed": (index * 31 + tick) % 500_000, "dlspeed": tick }),
            )
        })
        .collect();
    json!({ "rid": tick + 2, "torrents": torrents, "server_state": { "up_info_speed": tick } })
}

pub(crate) fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[test]
#[ignore = "measures the provider's tick; run it with --release --nocapture"]
fn bench() {
    for count in [100, 1_000, 5_000, 10_000] {
        let mut provider = Provider::default();
        provider.data.apply(&full(count));
        provider.changed().unwrap();
        let mut ticks = Vec::new();
        for tick in 0..30 {
            let answer = delta(count, tick);
            let started = Instant::now();
            provider.data.apply(&answer);
            provider.changed().unwrap();
            ticks.push(started.elapsed());
            assert!(
                matches!(provider.last.as_ref().unwrap().get("rows"), Some(Data::VirtualList(rows)) if rows.len()==count)
            );
        }
        ticks.sort();
        println!(
            "{}",
            json!({
                "torrents": count,
                "median_ms": format!("{:.2}", millis(ticks[ticks.len() / 2])),
                "max_ms": format!("{:.2}", millis(ticks[ticks.len() - 1])),
            })
        );
    }
}

/// Riptide as the app loads it: the shell, its mods and components.
pub(crate) fn workspace() -> Workspace {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::bundled(repo.join("app"), vec![], AppLayer {
        path: repo.join("examples/riptide"),
        keep: vec![],
    });
    Workspace::open(roots, false)
}

fn large() -> Provider {
    let mut provider = Provider {
        connected: true,
        ..Provider::default()
    };
    provider.data.apply(&full(10_000));
    provider
}

fn push(provider: &mut Provider, app: &mut Workspace) {
    let data = provider.changed().unwrap().expect("observable update");
    app.set_host("torrent", data);
    assert!(app.problems().is_empty(), "{:?}", app.problems());
}

const OWNER: &str = "torrents";

#[test]
fn large_library_draws_only_a_window_and_keeps_bulk_actions_bounded() {
    let mut provider = large();
    let mut app = workspace();
    push(&mut provider, &mut app);
    assert!(
        provider.changed().unwrap().is_none(),
        "an idle tick must not publish"
    );
    let first = app.list(OWNER, "table").unwrap();
    assert_eq!(first.count, 10_000);
    assert_eq!(first.rows.len(), ListWindow::FIRST.len);
    let before = app.views_run();
    assert!(app.set_list_window(OWNER, "table", ListWindow {
        start: 9000,
        len: 20
    }));
    assert_eq!(app.views_run(), before, "scrolling must not rerun the mod");
    let list = app.list(OWNER, "table").unwrap();
    assert_eq!((list.start, list.rows.len()), (9000, 20));
    let key = |app: &Workspace| {
        let moonframe_core::Node::Stack(row) = &app.list(OWNER, "table").unwrap().rows[0] else {
            panic!("table row")
        };
        row.key.clone().expect("virtual row has a stable key")
    };
    let id = key(&app);
    for start in [2000, 4000, 6000, 9000] {
        assert!(app.set_list_window(OWNER, "table", ListWindow { start, len: 20 }));
    }
    assert_eq!(key(&app), id);
    provider.receive_json(&json!({"check_all":true}));
    push(&mut provider, &mut app);
    let hashes = provider
        .last
        .as_ref()
        .unwrap()
        .get("selection")
        .unwrap()
        .get("hashes")
        .unwrap();
    let token = moonframe_providers::to_json(hashes);
    let mut remove = json!({"remove":{"hashes":token,"files":false}});
    assert!(remove.to_string().len() < 100);
    assert!(provider.expand_batch(&mut remove));
    assert_eq!(remove["remove"]["hashes"].as_array().unwrap().len(), 10_000);
    provider.receive_json(&json!({"query":"s01e01"}));
    push(&mut provider, &mut app);
    assert!(!provider.expand_batch(&mut json!({"stop":token})));
    let n = app.list(OWNER, "table").unwrap().count;
    assert!(n > 0 && n < 10_000);
    let list = app.list(OWNER, "table").unwrap();
    assert_eq!(
        list.scroll_to.as_ref().unwrap().to,
        moonframe_core::ListScroll::Row(1)
    );
    app.set_list_window(OWNER, "table", ListWindow { start: 0, len: 20 });
    assert_eq!(app.list(OWNER, "table").unwrap().rows.len(), 20);
    provider.receive_json(&json!({"sort":"size"}));
    push(&mut provider, &mut app);
    assert_eq!(app.list(OWNER, "table").unwrap().count, n);
    assert!(app.problems().is_empty(), "{:?}", app.problems());
}

#[test]
#[ignore = "measures the real Riptide Luau views, excluding GPU paint"]
fn bench_workspace() {
    let mut provider = large();
    let mut app = workspace();
    push(&mut provider, &mut app);
    for operation in ["scroll", "search", "sort", "select"] {
        // The window normally handles scroll_to. Keep a full viewport for
        // short search results in the headless workspace as well.
        app.set_list_window(OWNER, "table", ListWindow { start: 0, len: 24 });
        let mut times = Vec::new();
        for i in 0..30 {
            let start = Instant::now();
            if operation == "scroll" {
                assert!(app.set_list_window(OWNER, "table", ListWindow {
                    start: 100 + i * 237,
                    len: 24
                }));
            } else {
                let message = match operation {
                    "search" => json!({"query":if i%2==0{"s01e01"}else{""}}),
                    "sort" => json!({"sort":"size"}),
                    _ => json!({"select":format!("{i:040x}")}),
                };
                provider.receive_json(&message);
                push(&mut provider, &mut app);
            }
            times.push(start.elapsed());
            assert_eq!(app.list(OWNER, "table").unwrap().rows.len(), 24);
        }
        times.sort();
        println!(
            "{operation} at 10k: median {:.2} ms, max {:.2} ms",
            millis(times[15]),
            millis(times[29])
        );
    }
}
