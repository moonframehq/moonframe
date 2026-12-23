//! End-to-end tests for Wasm `desktop.objects` and `desktop.actions`
//! capabilities: real prebuilt guest fixture, Rust/Portable/Wasm parity,
//! host-only `desktop_event` queue + forgery/epoch guards, reload/unwatch
//! safety, absence/denial handling, strict bounded JSON and legacy worlds.
#![cfg(all(feature = "desktop", feature = "wasm"))]
#![allow(clippy::unwrap_used)]

#[path = "desktop_wasm/strict_and_legacy.rs"]
mod strict_and_legacy;

use {
    moonframe_core::{
        Data,
        entries::{Entries, RootPolicy},
    },
    moonframe_desktop::{
        AdmittedInput, BytesSource, CommandHandler, CommandSpec, DescribePermit, Description,
        DesktopClient, Error, Invocation, ObjectRef, ObjectSource, ReadOnce, Registry, Reporter,
        RequestId,
    },
    moonframe_providers::{
        Capabilities, Event, Natives, ProviderOptions, Providers,
        desktop::{
            ACTIONS_CAPABILITY, CONTROL_LIMIT, DesktopBinding, DesktopCapabilities,
            OBJECTS_CAPABILITY,
        },
    },
    serde_json::{Value, json},
    std::{
        fs,
        path::Path,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
            mpsc::{self, Receiver, RecvTimeoutError},
        },
        time::{Duration, Instant},
    },
};

const FIXTURE_WASM: &[u8] = include_bytes!("fixtures/desktop-guest/provider.wasm");
const TIMEOUT: Duration = Duration::from_secs(20);

/// Controlled command handler that exposes every admitted `(bytes, Reporter)`
/// so tests can drive transitions (`running`, `progress`, `complete`, `cancel`)
/// deterministically without sleeping or touching audio devices.
struct ControlledHandler {
    started: mpsc::Sender<(Vec<u8>, Reporter)>,
}

impl CommandHandler for ControlledHandler {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut input.open()?, &mut bytes).map_err(|_| Error::Denied)?;
        let _ = self.started.send((bytes, reporter));
        Ok(())
    }
}

struct OversizedSource;

impl ObjectSource for OversizedSource {
    fn describe(&self, _: &DescribePermit) -> Result<Description, Error> {
        Ok(Description::wav("x".repeat(CONTROL_LIMIT + 1024)))
    }

    fn open(&self, _: ReadOnce) -> Result<moonframe_desktop::BoundedReader, Error> {
        moonframe_desktop::BoundedReader::new(vec![1, 2, 3])
    }
}

fn next_published(events: &Receiver<Event>) -> Value {
    published_within(events, TIMEOUT)
        .unwrap_or_else(|| panic!("timed out waiting for provider publication"))
}

fn published_within(events: &Receiver<Event>, limit: Duration) -> Option<Value> {
    let deadline = Instant::now() + limit;
    loop {
        let remain = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(remain) {
            Ok(Event::Published { data, .. }) => return Some(moonframe_providers::to_json(&data)),
            Ok(Event::Failed { problem, .. }) => {
                panic!("provider failed unexpectedly: {problem}")
            },
            Ok(_) => {},
            Err(RecvTimeoutError::Timeout) => return None,
            Err(RecvTimeoutError::Disconnected) => panic!("the providers have gone"),
        }
    }
}

fn write_prebuilt_entry(
    root: &Path,
    id: &str,
    capabilities: &[&str],
    settings_toml: &str,
) -> std::path::PathBuf {
    let dir = root.join(id).join("provider");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("provider.wasm"), FIXTURE_WASM).unwrap();
    let caps = capabilities
        .iter()
        .map(|c| format!("'{c}'"))
        .collect::<Vec<_>>()
        .join(", ");
    fs::write(
        dir.join("provider.toml"),
        format!("kind = 'wasm'\ninterval = 60\ncapabilities = [{caps}]\n{settings_toml}"),
    )
    .unwrap();
    dir
}

fn start_entry_providers(
    root: &Path,
    id: &str,
    capabilities: Capabilities,
) -> (Providers, Receiver<Event>) {
    let entries = Entries::default();
    entries
        .add_root("acme", root, RootPolicy::default())
        .unwrap();
    entries.add_entry("acme", id, root.join(id)).unwrap();
    let (send, receive) = mpsc::channel();
    let providers = Providers::start_configured(
        entries.apply(root.into()),
        root.join("build"),
        Arc::new(move |event| {
            let _ = send.send(event);
        }),
        Natives::new(),
        None,
        ProviderOptions {
            capabilities,
            ..Default::default()
        },
    );
    (providers, receive)
}

fn send_cmd(providers: &mut Providers, provider: &str, cmd: Value) {
    let data = moonframe_providers::from_json(&cmd).unwrap();
    providers.send(provider, "tester", data).unwrap();
}

#[test]
fn prebuilt_wasm_and_rust_client_match_across_lifecycle_and_denials() {
    let registry = Registry::new();
    let (started_tx, started_rx) = mpsc::channel();
    let registration = Arc::new(Mutex::new(Some(
        registry
            .register(
                "player",
                CommandSpec::play_wav(),
                Arc::new(ControlledHandler {
                    started: started_tx,
                }),
            )
            .unwrap(),
    )));
    let source = Arc::new(BytesSource::wav("Pacific.wav", vec![7, 8, 9]).unwrap());
    let object_a = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let object_b = ObjectRef::wav("cabinet", "fs", "2").unwrap();

    // Direct Rust client baseline to assert parity on results & denials.
    let rust_client = registry.client();
    let rust_reg = registration.lock().unwrap();
    let _rust_grant = registry
        .offer(
            &rust_client,
            rust_reg.as_ref().unwrap(),
            object_a.clone(),
            source.clone(),
        )
        .unwrap();
    let rust_offers = rust_client.discover(&object_a).unwrap();
    assert_eq!(rust_offers.len(), 1);
    assert_eq!(rust_offers[0].spec.title_key, "player.play");
    assert!(rust_offers[0].enabled);
    assert_eq!(
        rust_client.invoke(Invocation {
            request: RequestId::new("rust-denied").unwrap(),
            target: rust_offers[0].target.clone(),
            object: Some(object_b.clone()),
        }),
        Err(Error::Denied)
    );
    drop(rust_reg);

    // Wasm guest bound to its own fresh Registry::client() per load.
    let bind_count = Arc::new(AtomicUsize::new(0));
    let desktop = DesktopCapabilities::new({
        let registry = registry.clone();
        let registration = registration.clone();
        let source = source.clone();
        let object_a = object_a.clone();
        let object_b = object_b.clone();
        let bind_count = bind_count.clone();
        move |caller| {
            if caller.provider != "acme:fixture" {
                return None;
            }
            bind_count.fetch_add(1, Ordering::SeqCst);
            let client = registry.client();
            let mut binding = DesktopBinding::new(client.clone());
            binding
                .bind_object("obj-fixture", &registry, object_a.clone(), source.clone())
                .ok()?;
            binding
                .bind_object("obj-second", &registry, object_b.clone(), source.clone())
                .ok()?;
            if let Some(reg) = registration.lock().unwrap().as_ref() {
                let grant = registry
                    .offer(&client, reg, object_a.clone(), source.clone())
                    .ok()?;
                binding.keep_grant(grant);
            }
            Some(binding)
        }
    });

    let mut caps = Capabilities::default();
    caps.register_desktop(desktop).unwrap();

    let root = tempfile::tempdir().unwrap();
    write_prebuilt_entry(
        root.path(),
        "fixture",
        &[OBJECTS_CAPABILITY, ACTIONS_CAPABILITY],
        "[settings]\nobject = 'obj-fixture'\n",
    );
    let (mut providers, events) = start_entry_providers(root.path(), "fixture", caps);

    // 1. Describe authorized object -> matches Description without leaking host internals.
    send_cmd(&mut providers, "acme:fixture", json!({"cmd": "describe"}));
    let pub1 = next_published(&events);
    assert_eq!(pub1["last"]["ok"], true, "{pub1}");
    assert_eq!(pub1["last"]["value"]["kind"], "audio");
    assert_eq!(pub1["last"]["value"]["label"], "Pacific.wav");
    assert_eq!(
        pub1["last"]["value"]["representations"],
        json!(["audio/wav"])
    );
    assert!(!pub1.to_string().contains("cabinet"));

    // 2. Foreign object alias -> denied (never reveals existence).
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "describe", "object": "obj-foreign"}),
    );
    let pub_denied = next_published(&events);
    assert_eq!(pub_denied["last"]["ok"], false);
    assert_eq!(pub_denied["last"]["code"], "denied");

    // 3. Discover offers -> matches Rust client offer title_key and availability.
    send_cmd(&mut providers, "acme:fixture", json!({"cmd": "discover"}));
    let pub_disc = next_published(&events);
    assert_eq!(pub_disc["last"]["ok"], true, "{pub_disc}");
    let offers = pub_disc["last"]["value"].as_array().unwrap();
    assert_eq!(offers.len(), 1);
    let offer_alias = offers[0]["offer"].as_str().unwrap().to_owned();
    assert!(offer_alias.starts_with("offer-"));
    assert_eq!(offers[0]["title_key"], rust_offers[0].spec.title_key);
    assert_eq!(offers[0]["availability"], "enabled");
    assert_eq!(offers[0]["representation"], "audio/wav");

    // 4. Disabled offer check (matches Rust Error::Disabled).
    registration
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .set_enabled(false);
    send_cmd(&mut providers, "acme:fixture", json!({"cmd": "discover"}));
    let pub_disabled_disc = next_published(&events);
    assert_eq!(
        pub_disabled_disc["last"]["value"][0]["availability"],
        "disabled"
    );
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "invoke", "request": "req-disabled", "offer": offer_alias}),
    );
    let pub_disabled_inv = next_published(&events);
    assert_eq!(pub_disabled_inv["last"]["ok"], false);
    assert_eq!(pub_disabled_inv["last"]["code"], "disabled");

    // Re-enable and invoke with real transfer, retry deduplication, and conflict check.
    registration
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .set_enabled(true);
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "invoke", "request": "req-7", "offer": offer_alias}),
    );
    let pub_inv = next_published(&events);
    assert_eq!(pub_inv["last"]["ok"], true, "{pub_inv}");
    let op_alias = pub_inv["last"]["value"]["op"].as_str().unwrap().to_owned();
    assert!(op_alias.starts_with("op-"));
    assert_eq!(pub_inv["last"]["value"]["seq"], "1");
    assert_eq!(pub_inv["last"]["value"]["state"], "accepted");

    let (bytes, reporter) = started_rx.recv_timeout(TIMEOUT).unwrap();
    assert_eq!(bytes, vec![7, 8, 9]);

    // Duplicate retry returns the exact same op alias without re-running handler.
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "invoke", "request": "req-7", "offer": offer_alias}),
    );
    let pub_retry = next_published(&events);
    assert_eq!(pub_retry["last"]["ok"], true);
    assert_eq!(pub_retry["last"]["value"]["op"], op_alias);
    assert!(started_rx.try_recv().is_err());

    // Wrong object with same offer -> denied (matches Rust Error::Denied).
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "invoke", "request": "req-other", "offer": offer_alias, "object": "obj-second"}),
    );
    let pub_wrong_obj = next_published(&events);
    assert_eq!(pub_wrong_obj["last"]["ok"], false);
    assert_eq!(pub_wrong_obj["last"]["code"], "denied");

    // 5. Watch -> host-only desktop_event delivered via queue -> guest re-queries status.
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "watch", "op": op_alias, "after": "1"}),
    );
    let pub_watch = next_published(&events);
    assert_eq!(pub_watch["last"]["ok"], true, "{pub_watch}");
    let sub_alias = pub_watch["last"]["value"]["subscription"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(sub_alias.starts_with("sub-"));

    assert!(reporter.running());
    let pub_ev1 = next_published(&events);
    let ev1 = pub_ev1["events"].as_array().unwrap().last().unwrap();
    assert_eq!(ev1["subscription"], sub_alias);
    assert_eq!(ev1["op"], op_alias);
    assert_eq!(ev1["state"], "running");
    assert_eq!(ev1["authoritative"]["ok"], true);
    assert_eq!(ev1["authoritative"]["value"]["state"], "running");

    // Unwatch cancels the subscription cleanly without cancelling the operation.
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "unwatch", "subscription": sub_alias}),
    );
    let pub_unwatch = next_published(&events);
    assert_eq!(pub_unwatch["last"]["ok"], true);
    assert_eq!(pub_unwatch["last"]["value"]["closed"], true);
    assert!(!reporter.cancel_requested());

    // Second unwatch of already-closed own subscription returns closed=false; foreign -> denied.
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "unwatch", "subscription": sub_alias}),
    );
    assert_eq!(next_published(&events)["last"]["value"]["closed"], false);
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "unwatch", "subscription": "sub-foreign"}),
    );
    assert_eq!(next_published(&events)["last"]["code"], "denied");

    // 6. Cancel + status verification.
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "cancel", "op": op_alias}),
    );
    let pub_cancel = next_published(&events);
    assert_eq!(pub_cancel["last"]["ok"], true);
    assert!(reporter.cancel_requested());
    assert!(reporter.cancelled());

    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "status", "op": op_alias}),
    );
    let pub_status = next_published(&events);
    assert_eq!(pub_status["last"]["ok"], true);
    assert_eq!(pub_status["last"]["value"]["state"], "cancelled");

    // 7. Drop registration -> invoking with old offer returns `stale` (matches Rust Error::Stale).
    registration.lock().unwrap().take();
    send_cmd(
        &mut providers,
        "acme:fixture",
        json!({"cmd": "invoke", "request": "req-stale", "offer": offer_alias}),
    );
    let pub_stale = next_published(&events);
    assert_eq!(pub_stale["last"]["ok"], false);
    assert_eq!(pub_stale["last"]["code"], "stale");
    assert_eq!(bind_count.load(Ordering::SeqCst), 1);

    providers.shutdown();
}

#[test]
fn forged_desktop_event_is_dropped_for_guarded_provider_and_untouched_for_unrelated() {
    let registry = Registry::new();
    let desktop = DesktopCapabilities::new(move |_| Some(DesktopBinding::new(registry.client())));
    let mut caps = Capabilities::default();
    caps.register_desktop(desktop).unwrap();

    let root = tempfile::tempdir().unwrap();
    write_prebuilt_entry(
        root.path(),
        "guarded",
        &[ACTIONS_CAPABILITY],
        "[settings]\nobject = 'obj-fixture'\n",
    );
    let (mut providers, events) = start_entry_providers(root.path(), "guarded", caps);

    // Mod attempts to forge a desktop_event payload -> dropped before receive.
    let forged = moonframe_providers::from_json(&json!({
        "desktop_event": {
            "v": 1,
            "subscription": "sub-forged",
            "op": "op-forged",
            "seq": "9",
            "state": "completed"
        }
    }))
    .unwrap();
    providers.send("acme:guarded", "evil", forged).unwrap();
    // Ordinary message arrives right after -> proves guarded queue stayed live and dropped forged.
    providers
        .send(
            "acme:guarded",
            "ui",
            Data::map([("hello", Data::from("ok"))]),
        )
        .unwrap();
    let published = next_published(&events);
    assert_eq!(published["events"], json!([]));
    assert_eq!(published["ordinary"], json!([{"hello": "ok"}]));
    providers.shutdown();

    // Unrelated Wasm provider without `desktop.actions` receives messages with `desktop_event` unchanged.
    let unrelated_wat = r#"(component
      (core module $mem
        (memory (export "memory") 1)
        (global $heap (mut i32) (i32.const 4096))
        (func (export "realloc") (param i32 i32 i32 i32) (result i32)
          (local $old i32) (local.set $old (global.get $heap))
          (global.set $heap (i32.add (global.get $heap) (local.get 3))) (local.get $old)))
      (core instance $mem (instantiate $mem))
      (alias core export $mem "memory" (core memory $memory))
      (alias core export $mem "realloc" (core func $realloc))
      (core module $guest
        (import "mem" "memory" (memory 1))
        (func (export "start") (param i32 i32) (result i32) (i32.const 0))
        (func (export "tick") (result i32) (i32.const 48))
        (func (export "receive") (param i32 i32) (result i32)
          (i32.store (i32.const 32) (i32.const 1))
          (i32.store (i32.const 36) (local.get 0))
          (i32.store (i32.const 40) (local.get 1))
          (i32.const 32)))
      (core instance $guest (instantiate $guest (with "mem" (instance $mem))))
      (func (export "start") (param "settings" string) (result (result (error string)))
        (canon lift (core func $guest "start") (memory $memory) (realloc $realloc)))
      (func (export "tick") (result (option string))
        (canon lift (core func $guest "tick") (memory $memory) (realloc $realloc)))
      (func (export "receive") (param "message" string) (result (option string))
        (canon lift (core func $guest "receive") (memory $memory) (realloc $realloc))))"#;
    let dir = root.path().join("unrelated/provider");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("provider.wasm"), unrelated_wat).unwrap();
    fs::write(dir.join("provider.toml"), "kind = 'wasm'\ninterval = 60\n").unwrap();
    let (mut providers, events) =
        start_entry_providers(root.path(), "unrelated", Capabilities::default());
    let payload = Data::map([("desktop_event", Data::map([("kept", Data::Bool(true))]))]);
    providers.send("acme:unrelated", "mod-a", payload).unwrap();
    assert_eq!(
        next_published(&events),
        json!({"desktop_event": {"kept": true}})
    );
    providers.shutdown();
}

#[test]
fn reload_and_revoke_invalidate_old_epoch_aliases_and_stop_watchers() {
    let registry = Registry::new();
    let (started_tx, started_rx) = mpsc::channel();
    let registration = Arc::new(
        registry
            .register(
                "player",
                CommandSpec::play_wav(),
                Arc::new(ControlledHandler {
                    started: started_tx,
                }),
            )
            .unwrap(),
    );
    let source = Arc::new(BytesSource::wav("Pacific.wav", vec![1, 2, 3]).unwrap());
    let object = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let bind_count = Arc::new(AtomicUsize::new(0));

    let desktop = DesktopCapabilities::new({
        let registry = registry.clone();
        let registration = registration.clone();
        let source = source.clone();
        let object = object.clone();
        let bind_count = bind_count.clone();
        move |_| {
            bind_count.fetch_add(1, Ordering::SeqCst);
            let client = registry.client();
            let mut binding = DesktopBinding::new(client.clone());
            binding
                .bind_object("obj-fixture", &registry, object.clone(), source.clone())
                .ok()?;
            let grant = registry
                .offer(&client, &registration, object.clone(), source.clone())
                .ok()?;
            binding.keep_grant(grant);
            Some(binding)
        }
    });
    let mut caps = Capabilities::default();
    caps.register_desktop(desktop.clone()).unwrap();

    let root = tempfile::tempdir().unwrap();
    let dir = write_prebuilt_entry(
        root.path(),
        "reloadable",
        &[OBJECTS_CAPABILITY, ACTIONS_CAPABILITY],
        "[settings]\nobject = 'obj-fixture'\n",
    );
    let (mut providers, events) = start_entry_providers(root.path(), "reloadable", caps);

    // Epoch 1: discover, invoke, watch.
    send_cmd(
        &mut providers,
        "acme:reloadable",
        json!({"cmd": "discover"}),
    );
    let old_offer = next_published(&events)["last"]["value"][0]["offer"]
        .as_str()
        .unwrap()
        .to_owned();
    send_cmd(
        &mut providers,
        "acme:reloadable",
        json!({"cmd": "invoke", "request": "req-1", "offer": old_offer}),
    );
    let old_op = next_published(&events)["last"]["value"]["op"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, old_reporter) = started_rx.recv_timeout(TIMEOUT).unwrap();
    send_cmd(
        &mut providers,
        "acme:reloadable",
        json!({"cmd": "watch", "op": old_op, "after": "1"}),
    );
    let old_sub = next_published(&events)["last"]["value"]["subscription"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(bind_count.load(Ordering::SeqCst), 1);

    // Reload the provider by updating settings -> epoch 2 starts and epoch 1 detaches.
    fs::write(
        dir.join("provider.toml"),
        "kind = 'wasm'\ninterval = 60\ncapabilities = ['desktop.objects', 'desktop.actions']\n[settings]\nobject = 'obj-fixture'\nreloaded = true\n",
    )
    .unwrap();
    providers.reload();

    // Wait for epoch 2 to handle a fresh describe call (proving epoch 2 is live and bound).
    // One still queued for epoch 1 when it is replaced goes unanswered, so
    // each try waits a moment only.
    let deadline = Instant::now() + TIMEOUT;
    loop {
        assert!(Instant::now() < deadline, "epoch 2 did not become ready");
        send_cmd(
            &mut providers,
            "acme:reloadable",
            json!({"cmd": "describe"}),
        );
        let answer = published_within(&events, Duration::from_secs(1));
        if bind_count.load(Ordering::SeqCst) >= 2
            && answer.is_some_and(|answer| answer["last"]["ok"] == true)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // Completing the old epoch's operation must NOT leak desktop_event into epoch 2.
    assert!(old_reporter.running());
    assert!(old_reporter.complete());

    // Old epoch aliases are all denied in epoch 2.
    send_cmd(
        &mut providers,
        "acme:reloadable",
        json!({"cmd": "status", "op": old_op}),
    );
    // Earlier tries may still be answered first, successfully.
    let status_old = loop {
        let answer = next_published(&events);
        if answer["last"]["ok"] != true {
            break answer;
        }
    };
    assert_eq!(status_old["last"]["code"], "denied");
    assert_eq!(status_old["events"], json!([]));

    send_cmd(
        &mut providers,
        "acme:reloadable",
        json!({"cmd": "invoke", "request": "req-2", "offer": old_offer}),
    );
    assert_eq!(next_published(&events)["last"]["code"], "denied");

    send_cmd(
        &mut providers,
        "acme:reloadable",
        json!({"cmd": "unwatch", "subscription": old_sub}),
    );
    assert_eq!(next_published(&events)["last"]["code"], "denied");

    // Host rollback (`revoke_all`) immediately makes all calls answer `unavailable`.
    desktop.revoke_all();
    send_cmd(
        &mut providers,
        "acme:reloadable",
        json!({"cmd": "describe"}),
    );
    assert_eq!(next_published(&events)["last"]["code"], "unavailable");
    providers.shutdown();
}
