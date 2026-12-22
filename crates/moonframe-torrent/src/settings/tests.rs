#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::{Window, fields},
    crate::{Provider, qbit::Client, tests::draw_riptide, vpn::Guard},
    serde_json::{Value, json},
    std::env,
};

/// A provider whose window is open on these engine values (shown units).
fn open(values: Value) -> Provider {
    let mut provider = Provider {
        connected: true,
        ..Provider::default()
    };
    provider.window = Window {
        open: true,
        values,
        categories: json!([{"name":"Movies","path":"/data/movies"},{"name":"TV","path":""}]),
        saved: vec!["listen_port".to_owned(), "category:TV".to_owned()],
        ..Window::default()
    };
    provider.window.undo = Some(serde_json::Map::from_iter([(
        "listen_port".to_owned(),
        json!(6881),
    )]));
    provider
}

fn every_default() -> Value {
    let mut values = fields::defaults(false);
    values["listen_port"] = json!(51413);
    values["save_path"] = json!("/data");
    values["temp_path"] = json!("/data/incomplete");
    values
}

#[test]
fn the_window_publishes_only_while_open() {
    let mut provider = Provider::default();
    assert_eq!(provider.published()["settings"], Value::Null);
    provider.window.open = true;
    assert_eq!(
        provider.published()["settings"]["defaults"]["max_connec"],
        500
    );
    provider.settings_message(&json!({"settings":"read"}));
    assert_eq!(
        provider.window.error.as_deref(),
        Some("qBittorrent refused it: Connect first")
    );
    provider.settings_message(&json!({"settings":"close"}));
    assert_eq!(provider.published()["settings"], Value::Null);
}

#[test]
fn a_server_switch_keeps_the_window_open_without_the_last_undo() {
    let mut provider = open(every_default());
    let next = std::mem::take(&mut provider.window).follow();
    assert!(next.open);
    assert!(next.undo.is_none() && next.saved.is_empty() && next.values.is_null());
}

#[test]
fn undo_needs_the_server_it_was_made_on() {
    let mut provider = open(every_default());
    provider.settings_message(&json!({"settings":"undo"}));
    assert!(
        provider.window.error.is_some(),
        "no client: nothing to undo here"
    );
}

#[test]
fn the_guard_locks_what_it_owns_and_refuses_changes_to_it() {
    let folder = env::temp_dir().join(format!("riptide-settings-locks-{}", std::process::id()));
    let mut provider = open(every_default());
    let mut guard = Guard::new(folder.join("vpn.json"), "native").unwrap();
    assert!(guard.locks().is_empty(), "nothing while the guard is off");
    guard
        .receive(&json!({"vpn":{"enabled":true,"port_method":"static","port":41722}}))
        .unwrap();
    provider.guard = Some(guard);
    let locks = &provider.published()["settings"]["locks"];
    for key in ["upnp", "lsd", "listen_port"] {
        assert!(
            locks[key].as_str().is_some_and(|why| !why.is_empty()),
            "{key}"
        );
    }
    assert!(locks.get("max_connec").is_none());
    assert!(provider.locked("listen_port").is_err());
    assert!(provider.locked("dht").is_ok());
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn riptide_draws_every_settings_page() {
    let mut values = every_default();
    values["max_connec"] = json!(200);
    values["banned_IPs"] = json!(["10.0.0.1", "::1"]);
    values["excluded_file_names"] = json!(["*.nfo"]);
    let provider = open(values);
    let mut published = provider.published();
    published["engine"]["connected"] = json!(true);
    let mut messages = vec![
        json!("open"),
        json!({"edit":"url","value":"http://localhost:8081"}),
    ];
    for page in [
        "connection",
        "speed",
        "bittorrent",
        "downloads",
        "ipfilter",
        "proxy",
        "server",
        "changed",
    ] {
        messages.push(json!({ "select": page }));
    }
    messages.push(json!({"msg":"search","value":"port"}));
    messages.push(json!({"msg":"search","value":"nothing matches this"}));
    messages.push(json!("clear-search"));
    messages.push(json!("closed"));
    draw_riptide("settings", &published, &messages);
    // Not connected: every page says so, and the server page still draws.
    let mut offline = Provider::default().published();
    offline["settings"] = json!({"values":{},"defaults":{},"locks":{},"categories":[],"saved":[]});
    draw_riptide("settings", &offline, &[
        json!({"select":"speed"}),
        json!({"select":"server"}),
    ]);
}

/// Against a real qBittorrent (`live_qbittorrent`'s variables): reads its
/// settings, changes two, undoes them, sets a category's folder and puts
/// everything back.
#[test]
#[ignore = "needs a running qBittorrent"]
fn live_settings_round_trip() {
    let _live = crate::tests::LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut provider = Provider {
        client: Some(Client::new(crate::account(&Value::Null))),
        ..Provider::default()
    };
    provider.refresh();
    assert!(provider.connected, "{:?}", provider.error);
    provider.settings_message(&json!({"settings":"read"}));
    assert_eq!(provider.window.error, None);
    let before = provider.window.values.clone();
    for key in [
        "listen_port",
        "max_connec",
        "encryption",
        "banned_IPs",
        "dl_limit",
    ] {
        assert!(before.get(key).is_some(), "{key} missing from {before}");
    }
    let connections = before["max_connec"].as_i64().unwrap();
    let wanted = if connections == 123 {
        124
    } else {
        123
    };
    provider.settings_message(&json!({"settings":{"set":{"max_connec":wanted,"dl_limit":"77"}}}));
    assert_eq!(provider.window.error, None);
    assert_eq!(provider.window.values["max_connec"], wanted);
    assert_eq!(provider.window.values["dl_limit"], 77);
    // Text fields send their value beside the request; the same value again
    // sends nothing and keeps the undo.
    provider.settings_message(&json!({"settings":{"field":"dl_limit"},"value":"77"}));
    assert!(provider.window.undo.is_some());
    provider.settings_message(&json!({"settings":"undo"}));
    assert_eq!(provider.window.error, None);
    assert_eq!(provider.window.values["max_connec"], before["max_connec"]);
    assert_eq!(provider.window.values["dl_limit"], before["dl_limit"]);
    assert!(provider.window.undo.is_none());
    provider.settings_message(&json!({"settings":{"set":{"anonymous_mode":true}}}));
    assert!(provider.window.error.is_some());
    provider.settings_message(&json!({"settings":{"append":"banned_IPs"},"value":"192.0.2.7"}));
    assert_eq!(provider.window.error, None);
    assert!(
        provider.window.values["banned_IPs"]
            .as_array()
            .unwrap()
            .contains(&json!("192.0.2.7"))
    );
    provider.settings_message(&json!({"settings":"undo"}));
    assert_eq!(provider.window.values["banned_IPs"], before["banned_IPs"]);
    let client = provider.client.as_mut().unwrap();
    client
        .post_form("torrents/createCategory", &[
            ("category", "riptide-settings-test"),
            ("savePath", ""),
        ])
        .unwrap();
    provider.settings_message(&json!({"settings":"read"}));
    // A category edit leaves nothing for Undo to reverse.
    provider.settings_message(&json!({"settings":{"set":{"max_connec":wanted}}}));
    assert!(provider.window.undo.is_some());
    provider.settings_message(&json!({"settings":{"category":"riptide-settings-test"},"value":"/tmp/riptide-settings-test"}));
    assert_eq!(provider.window.error, None);
    assert!(provider.window.undo.is_none());
    provider.settings_message(&json!({"settings":{"set":{"max_connec":connections}}}));
    let folder = provider
        .window
        .categories
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "riptide-settings-test")
        .unwrap()["path"]
        .clone();
    assert!(
        folder.as_str().unwrap().contains("riptide-settings-test"),
        "{folder}"
    );
    let client = provider.client.as_mut().unwrap();
    client
        .post_form("torrents/removeCategories", &[(
            "categories",
            "riptide-settings-test",
        )])
        .unwrap();
}

/// The built-in engine answers the same settings, keeps them across a
/// restart, and reports only what it does (no pex, no incomplete folder).
#[cfg(feature = "native")]
#[test]
fn native_settings_round_trip_and_persist() {
    if !moonframe_libtorrent::available() {
        eprintln!("no libtorrent in this build: skipped");
        return;
    }
    let root = env::temp_dir().join(format!("riptide-settings-native-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("native.json"),
        json!({"interface":if cfg!(target_os = "macos") {"lo0"} else {"lo"},"listen_port":0,"lsd":false,"upnp":false,"dht":false})
            .to_string(),
    )
    .unwrap();
    let blocklist = root.join("list.p2p");
    std::fs::write(&blocklist, "Test:192.0.2.0-192.0.2.255\n").unwrap();
    let start = |root: &std::path::Path| {
        let mut provider = Provider {
            client: Some(Client::Native(Box::new(
                crate::native::Native::start(root, false).unwrap(),
            ))),
            ..Provider::default()
        };
        provider.refresh();
        assert!(provider.connected, "{:?}", provider.error);
        provider.settings_message(&json!({"settings":"read"}));
        provider
    };
    let mut provider = start(&root);
    let values = provider.window.values.clone();
    assert_eq!(values["max_connec"], 500);
    assert!(values.get("pex").is_none() && values.get("temp_path").is_none());
    assert_eq!(
        provider.published()["settings"]["defaults"]["alt_dl_limit"],
        1024
    );
    // A blocklist that cannot be read is refused, not saved.
    provider.settings_message(&json!({"settings":{"set":{
        "ip_filter_enabled": true, "ip_filter_path": root.join("missing.p2p"),
    }}}));
    assert!(
        provider
            .window
            .error
            .as_deref()
            .is_some_and(|e| e.contains("missing.p2p"))
    );
    assert!(!provider.adds_stopped());
    provider.settings_message(&json!({"settings":{"set":{
        "max_connec": 40, "encryption": 1, "bittorrent_protocol": 1, "add_stopped_enabled": true,
        "ip_filter_enabled": true, "ip_filter_path": blocklist, "banned_IPs": ["198.51.100.4"],
    }}}));
    assert_eq!(provider.window.error, None);
    // Undo puts back the engine's own bytes (512 B/s, set elsewhere), not
    // the whole KiB/s the window shows for them.
    let engine_limit = |provider: &mut Provider| {
        provider
            .client
            .as_mut()
            .unwrap()
            .get_json("app/preferences")
            .unwrap()["dl_limit"]
            .clone()
    };
    provider
        .client
        .as_mut()
        .unwrap()
        .post_form("app/setPreferences", &[("json", r#"{"dl_limit":512}"#)])
        .unwrap();
    provider.settings_message(&json!({"settings":{"field":"dl_limit"},"value":"2"}));
    assert_eq!(engine_limit(&mut provider), 2048);
    provider.settings_message(&json!({"settings":"undo"}));
    assert_eq!(provider.window.error, None);
    assert_eq!(engine_limit(&mut provider), 512);
    drop(provider);
    let provider = start(&root);
    let values = &provider.window.values;
    assert_eq!(values["max_connec"], 40);
    assert_eq!(values["encryption"], 1);
    assert_eq!(values["add_stopped_enabled"], true);
    assert!(
        provider.adds_stopped(),
        "the Add dialog's default follows it"
    );
    assert_eq!(values["banned_IPs"], json!(["198.51.100.4"]));
    let _ = std::fs::remove_dir_all(root);
}
