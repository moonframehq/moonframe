#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::{Fixes, SHOWN, collect},
    crate::{Provider, model::Activity},
    serde_json::{Value, json},
    std::{
        env, fs,
        time::{Duration, Instant},
    },
};

const A: &str = "aaaa";
const B: &str = "bbbb";
const C: &str = "cccc";

/// A connected provider with three torrents: A errors at its tracker, B
/// downloads stalled with no seeds, C waits for its metadata.
fn provider() -> Provider {
    let mut provider = Provider {
        connected: true,
        ..Provider::default()
    };
    provider.data.apply(&json!({
        "rid": 1,
        "full_update": true,
        "torrents": {
            A: { "name": "Alpha", "state": "stalledUP", "progress": 1.0, "size": 10,
                 "has_tracker_error": true, "private": true },
            B: { "name": "Beta", "state": "stalledDL", "progress": 0.5, "size": 1000,
                 "num_seeds": 0, "num_complete": 0 },
            C: { "name": "Gamma", "state": "metaDL", "progress": 0.0, "size": 0 },
        },
        "trackers": { "https://tracker.example/announce/secret": [A] },
        "server_state": { "free_space_on_disk": 100_000_000_000_i64 },
    }));
    provider
}

fn ids(provider: &Provider) -> Vec<String> {
    let fixes = provider.fixes.json(true);
    fixes["list"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["id"].as_str().unwrap().to_owned())
        .collect()
}

fn step(provider: &mut Provider) {
    provider.fixes.at = None;
    provider.fixes.feeds_at = Some(Instant::now());
    provider.fixes_step();
}

#[test]
fn tracker_errors_show_once_a_host_without_the_passkey() {
    let mut provider = provider();
    step(&mut provider);
    let list = provider.fixes.json(true)["list"].clone();
    let tracker = list
        .as_array()
        .unwrap()
        .iter()
        .find(|issue| issue["id"] == "tracker:tracker.example")
        .expect("a tracker issue");
    assert_eq!(tracker["level"], "error");
    assert!(!tracker.to_string().contains("secret"));
    assert_eq!(
        tracker["actions"][0]["action"]["msg"],
        json!({ "fix_reannounce": "tracker:tracker.example" })
    );
}

#[test]
fn stalled_and_metadata_wait_before_they_show() {
    let mut provider = provider();
    step(&mut provider);
    assert!(!ids(&provider).iter().any(|id| id.starts_with("stalled:")));
    assert!(!ids(&provider).iter().any(|id| id.starts_with("metadata:")));
    let long = Instant::now() - collect::STALLED - Duration::from_secs(1);
    provider
        .fixes
        .since
        .insert(B.to_owned(), (Activity::Stalled, long));
    provider
        .fixes
        .since
        .insert(C.to_owned(), (Activity::Metadata, long));
    step(&mut provider);
    let ids = ids(&provider);
    assert!(ids.contains(&format!("stalled:{B}")), "{ids:?}");
    assert!(ids.contains(&format!("metadata:{C}")), "{ids:?}");
    // A download that starts moving is forgotten.
    provider.data.apply(&json!({
        "rid": 2,
        "torrents": { B: { "state": "downloading", "num_seeds": 3 } },
    }));
    step(&mut provider);
    assert!(!provider.fixes.since.contains_key(B));
}

#[test]
fn hidden_issues_persist_per_server_and_show_again_when_they_change() {
    let dir = env::temp_dir().join(format!("riptide-fixes-{}", std::process::id()));
    let guard = dir.join("vpn.json");
    let mut provider = provider();
    provider.open_fixes(&guard, "http://one:8080");
    step(&mut provider);
    let before = provider.fixes.json(false)["count"].as_u64().unwrap();
    assert!(provider.receive_fix(&json!({ "fix_hide": "tracker:tracker.example" })));
    step(&mut provider);
    let fixes = provider.fixes.json(true);
    assert_eq!(fixes["count"].as_u64().unwrap(), before - 1);
    assert_eq!(fixes["hidden"], 1);
    assert!(!ids(&provider).contains(&"tracker:tracker.example".to_owned()));

    // Reopened, the same server remembers; another does not.
    let mut again = Provider::default();
    again.open_fixes(&guard, "http://one:8080");
    assert_eq!(again.fixes.hidden.len(), 1);
    let mut other = Provider::default();
    other.open_fixes(&guard, "http://two:8080");
    assert!(other.fixes.hidden.is_empty());

    // An error that turns into a warning is a change: it shows again.
    provider.data.apply(&json!({
        "rid": 2,
        "torrents": { A: { "has_tracker_error": false, "has_tracker_warning": true } },
    }));
    step(&mut provider);
    assert!(ids(&provider).contains(&"tracker:tracker.example".to_owned()));
    assert!(
        provider.fixes.hidden.is_empty(),
        "the stale hide is forgotten"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_list_publishes_only_while_its_page_shows() {
    let mut provider = provider();
    step(&mut provider);
    let published = provider.published();
    assert!(published["fixes"]["count"].as_u64().unwrap() > 0);
    assert!(published["fixes"].get("list").is_none());
    provider.choice.page = "fixes".to_owned();
    assert!(provider.published()["fixes"]["list"].is_array());
}

#[test]
fn an_engine_that_does_not_answer_hides_its_stale_issues() {
    let mut provider = provider();
    provider.connected = false;
    provider.error = Some("connection refused at 10.0.0.2".to_owned());
    step(&mut provider);
    assert_eq!(ids(&provider), ["engine"]);
    let list = provider.fixes.json(true)["list"].clone();
    assert_eq!(
        list[0]["actions"][0]["action"]["msg"],
        json!({ "reconnect": true })
    );
}

#[test]
fn a_disk_short_of_what_downloads_need_is_full() {
    let mut provider = provider();
    provider.data.apply(&json!({
        "rid": 2,
        "server_state": { "free_space_on_disk": 100 },
    }));
    step(&mut provider);
    let fixes = provider.fixes.json(true);
    let disk = fixes["list"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == "disk")
        .expect("a disk issue")
        .clone();
    assert_eq!(disk["level"], "error");
    // Not local: no folder to open.
    assert_eq!(disk["actions"], json!([]));
}

#[test]
fn library_issues_group_by_torrent_and_skip_removed_ones() {
    let provider = provider();
    let rows = [
        json!({ "hash": A, "name": "Alpha", "label": "Missing", "detail": "/d/a/1" }),
        json!({ "hash": A, "name": "Alpha", "label": "Missing", "detail": "/d/a/2" }),
        json!({ "hash": A, "name": "Alpha", "label": "Size changed", "detail": "/d/a/3" }),
        json!({ "hash": "gone", "name": "Gone", "label": "Missing", "detail": "/d/g" }),
    ];
    let issues = collect::files(&rows, &provider.data);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].id, format!("files:{A}"));
    assert_eq!(issues[0].signature, "2 missing, 1 size changed");
    assert_eq!(
        issues[0].actions[0]["action"]["msg"],
        json!({ "fix_recheck": format!("files:{A}") })
    );
}

#[test]
fn failing_feeds_are_found_in_folders() {
    let items = json!({
        "News": { "Daily": { "url": "https://a", "hasError": true, "title": "Daily news" } },
        "Fine": { "url": "https://b", "hasError": false },
    });
    assert_eq!(collect::feeds(&items), [(
        "News\\Daily".to_owned(),
        "Daily news".to_owned()
    )]);
}

#[test]
fn a_long_list_is_cut_and_says_how_many_more() {
    let fixes = Fixes {
        found: (0..SHOWN + 5)
            .map(|n| collect::feed(&n.to_string(), "x"))
            .collect(),
        ..Fixes::default()
    };
    let out: Value = fixes.json(true);
    assert_eq!(out["list"].as_array().unwrap().len(), SHOWN);
    assert_eq!(out["more"], 5);
    assert_eq!(out["count"], SHOWN + 5);
}

#[test]
fn a_tracker_outage_over_many_torrents_publishes_one_small_issue() {
    let count = 10_001;
    let hashes: Vec<String> = (0..count).map(|i| format!("{i:040x}")).collect();
    let torrents: serde_json::Map<String, Value> = hashes
        .iter()
        .map(|h| {
            (
                h.clone(),
                json!({ "name": h, "state": "stalledUP", "has_tracker_error": true }),
            )
        })
        .collect();
    let mut provider = Provider {
        connected: true,
        ..Provider::default()
    };
    provider.data.apply(&json!({
        "rid": 1, "full_update": true, "torrents": torrents,
        "trackers": { "https://down.example/announce": hashes },
    }));
    provider.choice.page = "fixes".to_owned();
    step(&mut provider);
    let published = provider.published();
    let list = published["fixes"]["list"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert!(list[0].to_string().len() < 1_000);
    assert_eq!(provider.fixes.found[0].hashes.len(), count);
}

#[test]
fn a_torrent_on_two_trackers_names_both_not_one() {
    let mut provider = provider();
    provider.data.apply(&json!({
        "rid": 2,
        "trackers": { "https://other.example/announce": [A] },
    }));
    step(&mut provider);
    let ids = ids(&provider);
    assert!(
        ids.contains(&"tracker:other.example,tracker.example".to_owned()),
        "{ids:?}"
    );
    assert!(!ids.contains(&"tracker:tracker.example".to_owned()));
}

#[test]
fn hides_wait_for_their_source_before_they_are_forgotten() {
    let mut provider = provider();
    for id in [
        format!("files:{A}"),
        format!("stalled:{B}"),
        "rss:News".to_owned(),
        "tracker:gone.example".to_owned(),
    ] {
        provider.fixes.hidden.insert(id, String::new());
    }
    step(&mut provider);
    let hidden: Vec<&String> = provider.fixes.hidden.keys().collect();
    // No scan yet, the stall too recent, no feed read: kept. The trackers
    // are known: the hide of a tracker no longer failing goes.
    assert_eq!(hidden, [
        &format!("files:{A}"),
        &"rss:News".to_owned(),
        &format!("stalled:{B}")
    ]);
    // Once the torrent is gone, its hides go too.
    provider
        .data
        .apply(&json!({ "rid": 2, "torrents_removed": [A, B] }));
    step(&mut provider);
    assert_eq!(provider.fixes.hidden.keys().collect::<Vec<_>>(), [
        &"rss:News".to_owned()
    ]);
}

#[test]
fn torrents_the_engine_reports_in_error_show_with_a_check() {
    let mut provider = provider();
    provider
        .data
        .apply(&json!({ "rid": 2, "torrents": { B: { "state": "missingFiles" } } }));
    step(&mut provider);
    let issue = provider
        .fixes
        .found
        .iter()
        .find(|i| i.id == format!("error:{B}"))
        .unwrap();
    assert_eq!(issue.signature, "missing");
    assert_eq!(
        issue.actions[0]["action"]["msg"],
        json!({ "fix_recheck": format!("error:{B}") })
    );
    assert_eq!(issue.hashes, [B]);
}

#[test]
fn only_the_measured_disk_is_judged() {
    let server = |free: i64| {
        json!({ "free_space_on_disk": free })
            .as_object()
            .unwrap()
            .clone()
    };
    assert!(collect::disk(&server(100_000_000_000), true).is_none());
    assert_eq!(
        collect::disk(&server(2_000_000_000), true).unwrap().level,
        "warning"
    );
    let full = collect::disk(&server(100), false).unwrap();
    assert_eq!((full.level, full.signature.as_str()), ("error", "full"));
    assert!(
        full.actions.is_empty(),
        "a remote disk has no folder to open"
    );
}

#[test]
fn a_file_issue_goes_only_once_its_check_finds_every_piece() {
    let mut provider = provider();
    provider
        .fixes
        .rechecks
        .insert(A.to_owned(), (Instant::now(), false));
    provider
        .fixes
        .rechecks
        .insert(B.to_owned(), (Instant::now(), false));
    provider.data.apply(&json!({
        "rid": 2,
        "torrents": { A: { "state": "checkingUP" }, B: { "state": "checkingDL" } },
    }));
    step(&mut provider);
    assert_eq!(provider.fixes.rechecks.len(), 2, "still checking");
    // A finds every piece; B ends with pieces missing.
    provider.data.apply(&json!({
        "rid": 3,
        "torrents": { A: { "state": "stalledUP" }, B: { "state": "stoppedDL" } },
    }));
    let torrents = {
        let mut built = provider.built.borrow_mut();
        built.update(&provider.data);
        built.torrents().to_vec()
    };
    assert_eq!(provider.fixes.finished_rechecks(&torrents), [A]);
    assert!(provider.fixes.rechecks.is_empty());
}

#[test]
fn a_hidden_stall_shows_again_once_it_ended_and_came_back() {
    let mut provider = provider();
    provider
        .fixes
        .hidden
        .insert(format!("stalled:{B}"), String::new());
    step(&mut provider);
    assert!(provider.fixes.hidden.contains_key(&format!("stalled:{B}")));
    provider
        .data
        .apply(&json!({ "rid": 2, "torrents": { B: { "state": "downloading", "num_seeds": 2 } } }));
    step(&mut provider);
    assert!(provider.fixes.hidden.is_empty());
}

#[test]
fn show_for_many_torrents_opens_the_review_with_warnings_too() {
    let mut provider = provider();
    provider.data.apply(&json!({
        "rid": 2,
        "torrents": { B: { "has_tracker_warning": true } },
        "trackers": { "https://tracker.example/announce/secret": [A, B] },
    }));
    step(&mut provider);
    let issue = provider
        .fixes
        .found
        .iter()
        .find(|i| i.id == "tracker:tracker.example")
        .unwrap();
    assert_eq!(issue.hashes.len(), 2);
    assert_eq!(
        issue.actions[1]["action"]["msg"],
        json!({ "page": "trackers", "review": { "group": "error", "offset": 0 } })
    );
}

/// How long finding the issues takes on a large library, one torrent in
/// fifty failing at its tracker and one in twenty stalled. Ignored: it only
/// measures.
///
/// ```sh
/// cargo test --release -p moonframe-torrent bench_fixes -- --ignored --nocapture
/// ```
#[test]
#[ignore = "measures finding the issues; run it with --release --nocapture"]
fn bench_fixes() {
    for count in [1_000, 10_000] {
        let torrents: serde_json::Map<String, Value> = (0..count)
            .map(|i| {
                let state = if i % 20 == 0 {
                    "stalledDL"
                } else {
                    "uploading"
                };
                (
                    format!("{i:040x}"),
                    json!({ "name": format!("t{i}"), "state": state, "progress": 0.5,
                            "size": 1_000_000, "has_tracker_error": i % 50 == 0 }),
                )
            })
            .collect();
        let trackers: serde_json::Map<String, Value> = (0..6)
            .map(|t| {
                let hashes: Vec<String> =
                    (t..count).step_by(6).map(|i| format!("{i:040x}")).collect();
                (
                    format!("https://tracker{t}.example/announce"),
                    json!(hashes),
                )
            })
            .collect();
        let mut provider = Provider {
            connected: true,
            ..Provider::default()
        };
        provider.data.apply(&json!({
            "rid": 1, "full_update": true, "torrents": torrents, "trackers": trackers,
            "server_state": { "free_space_on_disk": 1_000_000_000_000_i64 },
        }));
        step(&mut provider);
        let old = Instant::now() - collect::STALLED - Duration::from_secs(1);
        for (_, at) in provider.fixes.since.values_mut() {
            *at = old;
        }
        let mut times = Vec::new();
        for _ in 0..30 {
            let started = Instant::now();
            step(&mut provider);
            provider.fixes.json(true);
            times.push(started.elapsed());
        }
        times.sort();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        println!(
            "{}",
            json!({
                "torrents": count,
                "issues": provider.fixes.found.len(),
                "median_ms": format!("{:.2}", ms(times[15])),
                "max_ms": format!("{:.2}", ms(times[29])),
            })
        );
    }
}

/// Against a real qBittorrent (`RIPTIDE_QBITTORRENT_URL`, `_USERNAME`,
/// `_PASSWORD`): a magnet no peer has waits for its metadata and shows, the
/// feeds are read, and an engine that does not answer is the only issue.
#[test]
#[ignore = "needs a running qBittorrent"]
fn live_fixes() {
    use crate::{
        actions::{Action, Add},
        qbit::{Account, Client},
    };
    let _live = crate::tests::LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut provider = Provider {
        client: Some(Client::new(crate::account(&Value::Null))),
        ..Provider::default()
    };
    provider.refresh();
    assert!(provider.connected, "{:?}", provider.error);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let hash = format!("{nanos:040x}");
    assert!(provider.act(&Action::Add(Add {
        links: vec![format!("magnet:?xt=urn:btih:{hash}&dn=riptide-fixes")],
        ..Add::default()
    })));
    for _ in 0..100 {
        provider.refresh();
        // Queued first, then fetching metadata.
        if provider
            .data
            .torrents
            .get(&hash)
            .is_some_and(|t| t["state"] == "metaDL")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    step(&mut provider);
    assert!(
        provider.fixes.since.contains_key(&hash),
        "{:?}",
        provider.data.torrents.get(&hash)
    );
    let old = Instant::now() - collect::METADATA - Duration::from_secs(1);
    provider
        .fixes
        .since
        .insert(hash.clone(), (Activity::Metadata, old));
    step(&mut provider);
    assert!(ids(&provider).contains(&format!("metadata:{hash}")));
    // The feeds come from the engine itself.
    provider.fixes.at = None;
    provider.fixes.feeds_at = None;
    provider.fixes_step();
    assert!(provider.fixes.feeds_at.is_some());
    // No metadata, no files: keeping them is all a removal can do.
    assert!(
        provider.act(&Action::Remove {
            hashes: vec![hash],
            files: false,
        }),
        "{:?}",
        provider.notices.last().map(|n| &n.body)
    );

    provider.client = Some(Client::new(Account {
        url: "http://127.0.0.1:9".to_owned(),
        ..Account::default()
    }));
    provider.connected = false;
    provider.failed = None;
    provider.refresh();
    step(&mut provider);
    assert_eq!(ids(&provider), ["engine"]);
}
