//! Recording against real engines: the provider's own polls, sampled and
//! written as the worker writes them, then read back as the page reads.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::{
        report::Period,
        sample::Sampler,
        store::{Pending, Store},
        worker::{self, Ask},
    },
    crate::Provider,
    serde_json::Value,
    std::{thread, time::Duration},
};

/// Poll `polls` times a second apart, as the provider does, and record.
fn record(provider: &mut Provider, polls: usize) -> (Store, Pending, i64) {
    let mut sampler = Sampler::default();
    let mut pending = Pending::default();
    for _ in 0..polls {
        provider.refresh();
        assert!(provider.connected, "{:?}", provider.error);
        pending.add(&sampler.sample(&provider.data, crate::now(), false), 0);
        thread::sleep(Duration::from_secs(1));
    }
    // Every torrent carries the counters the sampler reads.
    for (hash, fields) in &provider.data.torrents {
        for key in ["uploaded", "downloaded"] {
            assert!(
                fields.get(key).is_some_and(Value::is_i64),
                "{hash} has no {key}"
            );
        }
    }
    let mut store = Store::memory();
    let now = crate::now();
    store.write(&pending, now).unwrap();
    (store, Pending::default(), now)
}

fn page(store: &Store, pending: &Pending, now: i64) -> Value {
    let ask = Ask {
        id: 1,
        period: Period::find("30m").unwrap(),
        torrent: None,
        span: None,
    };
    worker::answer(store, pending, &ask, now, 0)
}

/// Against a real qBittorrent, where `live_qbittorrent` finds it.
#[test]
#[ignore = "needs a running qBittorrent"]
fn live_qbittorrent_is_recorded() {
    let _live = crate::tests::LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut provider = Provider {
        client: Some(crate::Client::new(crate::account(&Value::Null))),
        ..Provider::default()
    };
    let (store, pending, now) = record(&mut provider, 5);
    let page = page(&store, &pending, now);
    assert_eq!(page["recorded"], true, "{page}");
    let covered: i64 = store
        .totals(10, now - 60, now + 10)
        .values()
        .map(|c| c.covered)
        .sum();
    assert!(covered >= 3, "four polls a second apart cover {covered} s");
}

/// The native engine, with nothing added: its polls are recorded too.
#[cfg(feature = "native")]
#[test]
fn the_native_engine_is_recorded() {
    if !moonframe_libtorrent::available() {
        eprintln!("no libtorrent in this build: skipped");
        return;
    }
    let state = std::env::temp_dir().join(format!("riptide-stats-native-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&state);
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        state.join("native.json"),
        serde_json::json!({ "listen_port": 0, "dht": false, "upnp": false, "lsd": false,
            "save_path": state.display().to_string() })
        .to_string(),
    )
    .unwrap();
    let mut provider = Provider {
        client: Some(crate::Client::Native(Box::new(
            crate::native::Native::start(&state, false).unwrap(),
        ))),
        ..Provider::default()
    };
    let (store, pending, now) = record(&mut provider, 3);
    assert_eq!(page(&store, &pending, now)["recorded"], true);
    drop(provider);
    let _ = std::fs::remove_dir_all(&state);
}
