#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::{Journal, endpoint, rows},
    crate::{model::Torrent, sync::Maindata},
    serde_json::{Value, json},
};

#[test]
fn endpoints_take_both_families() {
    let pair = |text| endpoint(text).map(|(ip, port)| (ip.to_string(), port));
    assert_eq!(pair("10.0.0.1:6881"), Some(("10.0.0.1".to_owned(), 6881)));
    assert_eq!(pair("[::1]:51413"), Some(("::1".to_owned(), 51413)));
    assert_eq!(pair("10.0.0.1"), None);
    assert_eq!(pair("10.0.0.1:0"), None);
    assert_eq!(pair("host.example:80"), None);
}

#[test]
fn peers_read_qbittorrents_fields_and_explain_flags() {
    let answer = json!({ "peers": {
        "1.2.3.4:5000": { "ip": "1.2.3.4", "port": 5000, "client": "qBittorrent 5.1",
            "flags": "D U I E P", "connection": "μTP", "progress": 0.5, "relevance": 0.25,
            "dl_speed": 10, "up_speed": 0, "downloaded": 2048, "uploaded": 0 },
        "[::1]:6000": { "ip": "::1", "port": 6000, "client": "Riptide", "flags": "? e",
            "progress": 1.0, "dl_speed": 5000, "up_speed": 100, "encryption": "" },
    }});
    let rows = rows::peers(&answer);
    // Fastest first.
    assert_eq!(rows[0]["address"], "[::1]:6000");
    assert_eq!(rows[0]["id"], "::1:6000");
    assert_eq!(rows[0]["encryption"], "Header");
    assert_eq!(rows[0]["connection"], "BT");
    let first = &rows[1];
    assert_eq!(first["flags"], "DUIEP");
    assert_eq!(first["encryption"], "RC4");
    assert_eq!(first["connection"], "μTP");
    assert_eq!(first["relevance"], "25%");
    assert_eq!(first["percent"], "50%");
    let legend = first["legend"].as_str().unwrap();
    assert!(
        legend.starts_with("D  downloading from them\nU  uploading to them"),
        "{legend}"
    );
    assert_eq!(legend.lines().count(), 5);
}

#[test]
fn pieces_become_few_runs_whatever_their_count() {
    // 10 pieces: two had, one downloading, the rest missing.
    let states = json!([2, 2, 1, 0, 0, 0, 0, 0, 2, 2]);
    let value = rows::pieces(&states, &Value::Null, &json!({ "piece_size": 16384 }), 1.5);
    assert_eq!(
        value["bar"],
        json!([
            { "from": 0.0, "to": 0.2, "kind": "have" },
            { "from": 0.2, "to": 0.3, "kind": "downloading" },
            { "from": 0.3, "to": 0.8, "kind": "missing" },
            { "from": 0.8, "to": 1.0, "kind": "have" },
        ])
    );
    assert_eq!(
        (value["have"].as_u64(), value["missing"].as_u64()),
        (Some(4), Some(5))
    );
    assert_eq!(value["piece_size"], "16.0 KiB");
    assert_eq!(value["copies"], "1.500");
    assert!(value["availability"].is_null());

    // A huge torrent: at most CELLS cells, so at most that many runs.
    let many: Vec<u8> = (0..100_000).map(|i| u8::from(i % 7 == 0) * 2).collect();
    let spread: Vec<i64> = (0..100_000).map(|i| i % 9).collect();
    let value = rows::pieces(&json!(many), &json!(spread), &json!({}), -1.0);
    let bar = value["bar"].as_array().unwrap();
    assert!(bar.len() <= rows::CELLS, "{}", bar.len());
    assert_eq!(bar.first().unwrap()["from"], 0.0);
    assert_eq!(bar.last().unwrap()["to"], 1.0);
    assert!(bar.iter().all(|run| run["kind"] == "partial"));
    // Each cell's fewest peers: some piece in every cell has none.
    assert_eq!(
        value["availability"],
        json!([{ "from": 0.0, "to": 1.0, "kind": "none" }])
    );
    assert_eq!(value["copies"], "");
}

#[test]
fn general_adds_the_properties_and_both_hashes() {
    let torrent = Torrent {
        hash: "ab".repeat(20),
        size: 1 << 20,
        ..Torrent::default()
    };
    let properties = json!({
        "pieces_num": 64, "piece_size": 16384, "pieces_have": 60, "nb_connections": 3,
        "nb_connections_limit": 100, "total_wasted": 0, "time_elapsed": 3600,
        "created_by": "mktorrent 1.1", "comment": "", "creation_date": -1,
        "infohash_v1": "ab".repeat(20), "infohash_v2": "",
    });
    let rows = rows::general(&torrent, &properties, 2.5, 1_000);
    let get = |label: &str| {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|row| row[0] == label)
            .map(|row| row[1].as_str().unwrap().to_owned())
    };
    assert_eq!(get("Pieces").unwrap(), "64 × 16.0 KiB (have 60)");
    assert_eq!(get("Connections").unwrap(), "3 of 100");
    assert_eq!(get("Availability").unwrap(), "2.500");
    assert_eq!(get("Created by").unwrap(), "mktorrent 1.1");
    assert_eq!(get("Info hash v1").unwrap(), "ab".repeat(20));
    assert_eq!(get("Info hash v2").unwrap(), "—");
    assert!(get("Comment").is_none(), "empty rows are left out");
    assert!(get("Created").is_none(), "qBittorrent's -1 is unknown");
    assert!(get("Info hash").is_none(), "replaced by the two");
    assert_eq!(get("Time active").unwrap(), "1h 0m");
}

#[test]
fn web_seeds_list_their_addresses() {
    let rows = rows::sources(&json!([{ "url": "https://a.example/x" }, { "nope": 1 }]));
    assert_eq!(
        rows,
        json!([{ "id": "https://a.example/x", "url": "https://a.example/x" }])
    );
}

fn torrent(state: &str, progress: f64, path: &str, tracker_error: bool) -> Value {
    json!({ "name": "t", "state": state, "progress": progress, "save_path": path,
        "has_tracker_error": tracker_error, "private": false })
}

fn kinds(journal: &Journal, hash: &str) -> Vec<String> {
    let mut kinds: Vec<String> = journal
        .read(hash, 10)
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["kind"].as_str().unwrap().to_owned())
        .collect();
    kinds.reverse();
    kinds
}

#[test]
fn the_journal_tells_what_happened_and_why() {
    let mut journal = Journal::in_memory("http://localhost:8080");
    let mut data = Maindata::default();
    // What is there at the start is not news.
    data.apply(&json!({ "rid": 1, "full_update": true, "torrents": {
        "old": torrent("stalledUP", 1.0, "/a", false),
    }}));
    journal.observe(&data, false, 1);
    assert!(kinds(&journal, "old").is_empty());

    data.apply(
        &json!({ "rid": 2, "torrents": { "new": torrent("downloading", 0.2, "/a", false) }}),
    );
    journal.observe(&data, false, 2);
    assert_eq!(kinds(&journal, "new"), ["added"]);

    data.apply(
        &json!({ "rid": 3, "torrents": { "new": { "progress": 1.0, "state": "uploading" } }}),
    );
    journal.observe(&data, false, 3);
    data.apply(&json!({ "rid": 4, "torrents": { "new": { "save_path": "/b" } }}));
    journal.observe(&data, false, 4);
    // A rule says why it stops; the guard's hold says so too.
    journal.because(
        &["new".to_owned()],
        "Stopped: its seeding requirement is met",
    );
    data.apply(&json!({ "rid": 5, "torrents": {
        "new": { "state": "stoppedUP" }, "old": { "state": "stoppedUP" },
    }}));
    journal.observe(&data, true, 5);
    data.apply(&json!({ "rid": 6, "torrents": { "new": { "state": "uploading", "has_tracker_error": true } }}));
    journal.observe(&data, false, 6);
    data.apply(&json!({ "rid": 7, "torrents": { "new": { "state": "stoppedUP" } }}));
    journal.observe(&data, false, 7);
    assert_eq!(kinds(&journal, "new"), [
        "added",
        "completed",
        "moved",
        "stopped",
        "started",
        "tracker",
        "stopped"
    ]);
    let read = journal.read("new", 10);
    let texts: Vec<&str> = read
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts[0], "Stopped", "the reason is used once");
    assert!(texts.contains(&"Stopped: its seeding requirement is met"));
    assert!(texts.contains(&"Moved to /b"));
    assert_eq!(kinds(&journal, "old"), ["held"]);

    data.apply(&json!({ "rid": 8, "torrents_removed": ["old"] }));
    journal.observe(&data, false, 8);
    assert_eq!(kinds(&journal, "old"), ["held", "removed"]);
}

/// Against a real qBittorrent holding a public torrent, as the live test
/// in `crate::tests` (`cargo test -p moonframe-torrent -- --ignored`).
#[test]
#[ignore = "needs a running qBittorrent with a public torrent"]
fn live_details_pane_on_qbittorrent() {
    use crate::{Provider, account, qbit::Client};
    let _live = crate::tests::LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut provider = Provider {
        client: Some(Client::new(account(&Value::Null))),
        ..Provider::default()
    };
    provider.refresh();
    assert!(provider.connected, "{:?}", provider.error);
    let hash = provider
        .data
        .torrents
        .iter()
        .find(|(_, fields)| fields["private"] != true)
        .map(|(hash, _)| hash.clone())
        .expect("add a public torrent first");
    let mut tab = |provider: &mut Provider, tab: &str| {
        provider.choice.selected = Some(hash.clone());
        provider.choice.tab = tab.to_owned();
        provider.fetched = None;
        provider.fetch_details().unwrap();
        provider.published()["selected"][tab].clone()
    };
    let general = tab(&mut provider, "general");
    assert!(general.to_string().contains("Info hash v1"), "{general}");
    let pieces = tab(&mut provider, "pieces");
    assert!(pieces["pieces"].as_u64().unwrap() > 0, "{pieces}");
    assert!(
        pieces["availability"].is_null(),
        "qBittorrent gives one number"
    );
    assert!(tab(&mut provider, "peers").is_array());

    let notice = |provider: &Provider| {
        let notice = provider.notices.last().unwrap();
        (notice.level, notice.title.clone(), notice.body.clone())
    };
    provider.receive_details(&json!({ "web_seed": { "add": "https://a.example/x" } }));
    if notice(&provider).2.contains("needs 5.1") {
        eprintln!("this qBittorrent is older than 5.1: web seeds left untested");
    } else {
        live_web_seeds(&mut provider, &mut tab, &notice);
    }
    provider.receive_details(&json!({ "add_peers": { "peers": "127.0.0.1:9" } }));
    assert_eq!(notice(&provider).0, "success", "{:?}", notice(&provider));
    provider.receive_details(&json!({ "ban_peers": ["192.0.2.55:6881"] }));
    assert_eq!(notice(&provider).0, "success", "{:?}", notice(&provider));
    let client = provider.client.as_mut().unwrap();
    let banned = client.get_json("app/preferences").unwrap()["banned_IPs"].clone();
    assert!(banned.as_str().unwrap().contains("192.0.2.55"), "{banned}");
}

#[allow(clippy::type_complexity)]
fn live_web_seeds(
    provider: &mut crate::Provider,
    tab: &mut dyn FnMut(&mut crate::Provider, &str) -> Value,
    notice: &dyn Fn(&crate::Provider) -> (&'static str, String, String),
) {
    assert_eq!(notice(provider).0, "success", "{:?}", notice(provider));
    provider.receive_details(&json!({ "web_seed": { "edit": { "from": "https://a.example/x", "to": "https://b.example/y" } } }));
    assert_eq!(notice(provider).0, "success", "{:?}", notice(provider));
    let sources = tab(provider, "sources");
    assert_eq!(
        sources,
        json!([{ "id": "https://b.example/y", "url": "https://b.example/y" }])
    );
    provider.receive_details(&json!({ "web_seed": { "remove": "https://b.example/y" } }));
    assert_eq!(tab(provider, "sources"), json!([]));
}
