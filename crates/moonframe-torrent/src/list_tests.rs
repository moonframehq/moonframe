#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    crate::{Provider, group},
    moonframe_providers::to_json,
    serde_json::{Value, json},
};

const FULL: &str = include_str!("../tests/fixtures/maindata-full.json");
const SINTEL: &str = "08ada5a7a6183aae1e09d831df6748d566095a10";
const PRELINGER: &str = "aaaabbbbccccddddeeeeffff0000111122223333";

fn provider() -> Provider {
    let mut provider = Provider::default();
    provider.data.apply(&serde_json::from_str(FULL).unwrap());
    provider
}

fn send(provider: &mut Provider, message: Value) -> Option<bool> {
    let mut message = message;
    let out = provider.receive_list(&mut message);
    if out.is_none() {
        provider.receive_json(&message);
    }
    out
}

fn published(provider: &Provider) -> Value {
    to_json(&provider.snapshot().unwrap())
}

fn ids(value: &Value) -> Vec<String> {
    value["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn groups_come_with_headings_and_fold() {
    let mut provider = provider();
    send(&mut provider, json!({"group": "category"}));
    let out = published(&provider);
    let rows = ids(&out);
    assert_eq!(rows[0], "group:Linux ISOs");
    let heading = &out["rows"][0];
    assert_eq!(heading["group"], true);
    assert_eq!(heading["count"], 1);
    assert_eq!(out["shown"], 6, "headings are not torrents");
    assert_eq!(
        rows.last().map(String::as_str),
        Some(PRELINGER),
        "Uncategorized last"
    );
    let open = rows.len();

    send(&mut provider, json!({"fold": "group:Open movies"}));
    let out = published(&provider);
    assert_eq!(ids(&out).len(), open - 4, "the four films fold away");
    assert!(provider.list.collapsed("Open movies"));
    send(&mut provider, json!({"group": "status"}));
    assert!(
        !provider.list.collapsed("Open movies"),
        "each grouping its own"
    );
    assert_eq!(
        send(&mut provider, json!({"group": "nonsense"})),
        Some(true)
    );
    assert_eq!(provider.list.group, "status");
}

#[test]
fn a_heading_checks_its_group_and_inverting_flips_the_list() {
    let mut provider = provider();
    send(&mut provider, json!({"group": "category"}));
    send(&mut provider, json!({"check": "group:Open movies"}));
    assert_eq!(provider.checked.len(), 4);
    let out = published(&provider);
    let heading = out["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "group:Open movies")
        .unwrap();
    assert_eq!(heading["checked"], true);
    assert_eq!(out["summary"]["count"], 4);
    send(&mut provider, json!({"check": "group:Open movies"}));
    assert!(provider.checked.is_empty(), "again: none");

    send(&mut provider, json!({"check": SINTEL}));
    send(&mut provider, json!({"check_invert": true}));
    assert_eq!(provider.checked.len(), 5);
    assert!(!provider.checked.contains(SINTEL));
}

#[test]
fn shift_sorts_second_and_columns_keep_the_name_first() {
    let mut provider = provider();
    send(&mut provider, json!({"sort": "category"}));
    assert!(!provider.choice.descending, "text from A");
    send(&mut provider, json!({"sort": "size", "shift": true}));
    assert_eq!(provider.list.then, Some(("size".to_owned(), true)));
    let out = published(&provider);
    let rows = ids(&out);
    // Uncategorized first, then the ISOs, then the films biggest first.
    assert_eq!(rows[0], PRELINGER);
    assert_eq!(rows[2], "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c");
    send(&mut provider, json!({"sort": "size", "shift": true}));
    assert_eq!(provider.list.then, Some(("size".to_owned(), false)));
    send(&mut provider, json!({"sort": "size"}));
    assert_eq!(provider.list.then, None, "a first sort is not also second");

    send(
        &mut provider,
        json!({"columns": ["ratio", "bogus", "added", "ratio"]}),
    );
    assert_eq!(provider.list.columns(), ["name", "ratio", "added"]);
    send(&mut provider, json!({"columns": []}));
    assert_eq!(provider.list.columns().len(), 11, "none: the default");
}

#[test]
fn a_drop_sets_the_category_and_a_filter_action_takes_its_torrents() {
    let mut provider = provider();
    let mut over = json!({"drop_on": {"kind": "category", "id": "tv"}, "phase": "over", "from": "torrents", "carry": {"hash": SINTEL}});
    assert_eq!(provider.receive_list(&mut over), Some(false));
    let mut drop = json!({"drop_on": {"kind": "tag", "id": "keep"}, "phase": "drop", "from": "torrents", "carry": {"hash": SINTEL}});
    assert_eq!(provider.receive_list(&mut drop), None);
    assert_eq!(drop, json!({"tags": {"hashes": [SINTEL], "add": ["keep"]}}));
    let mut forged = json!({"drop_on": {"kind": "category", "id": "tv"}, "phase": "drop", "from": "filters", "carry": {"hash": SINTEL}});
    assert_eq!(provider.receive_list(&mut forged), Some(false));

    let mut start = json!({"start": {"filter": {"kind": "category", "id": "Open movies"}}});
    provider.list.menu = Some(SINTEL.to_owned());
    assert_eq!(provider.receive_list(&mut start), None);
    assert_eq!(start["start"].as_array().unwrap().len(), 4);
    assert!(provider.list.menu.is_none(), "an action closes the menu");
}

#[test]
fn the_menu_copies_without_passkeys_and_a_query_takes_conditions() {
    let mut provider = provider();
    send(&mut provider, json!({"menu": SINTEL}));
    let out = published(&provider);
    assert_eq!(out["menu"]["hash_v1"], SINTEL);
    let magnet = out["menu"]["magnet"].as_str().unwrap();
    assert_eq!(magnet, format!("magnet:?xt=urn:btih:{SINTEL}&dn=Sintel"));
    assert_eq!(
        out["menu"]["content_path"],
        "/Users/admin/Downloads/seed/Sintel"
    );
    send(&mut provider, json!({"menu": false}));
    assert!(published(&provider)["menu"].is_null());

    provider.receive_json(&json!({"query": "cat:\"open movies\" -sintel size:>200mb"}));
    let out = published(&provider);
    assert_eq!(out["shown"], 2, "Cosmos Laundromat and Big Buck Bunny");
    assert!(group::known("added"));
}
