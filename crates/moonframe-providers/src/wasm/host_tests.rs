//! Exercise the actual component import, not only registry dispatch.
use {
    crate::{Caller, Capabilities, Event, HostCapability, ProviderOptions, Providers},
    moonframe_core::{
        Data,
        entries::{Entries, RootPolicy},
    },
    std::{
        fs,
        sync::{Arc, mpsc},
        time::Duration,
    },
};

#[test]
fn installation_builds_real_components_and_isolates_same_named_crates() {
    let temp = tempfile::tempdir().unwrap();
    let cache = temp.path().join("cache");
    let staged = temp.path().join("incoming");
    let installed = temp.path().join("installed");
    fs::create_dir(&staged).unwrap();
    fs::write(
        staged.join("Cargo.toml"),
        r#"
        [package]
        name = "plugin"
        version = "0.1.0"
        edition = "2024"
        [lib]
        name = "guest"
        path = "guest.rs"
        crate-type = ["cdylib"]
        [workspace]
    "#,
    )
    .unwrap();
    fs::write(staged.join("guest.rs"), "").unwrap();
    let first = crate::build_wasm(&staged, &installed, &cache).unwrap();
    let path = first.as_ref().to_owned();
    assert!(path.ends_with("guest.wasm"));
    // Another app building for this installation must wait even after
    // Cargo exits, until the component has been read.
    let cache_dir = fs::read_dir(&cache)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let other_app = fs::File::options()
        .write(true)
        .open(cache_dir.join("provider.lock"))
        .unwrap();
    assert!(matches!(
        other_app.try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));
    wasmtime::component::Component::from_file(&wasmtime::Engine::default(), &first).unwrap();
    drop(first);
    other_app.try_lock().unwrap();
    fs::rename(&staged, &installed).unwrap();
    let cargo = crate::wasm::cargo().unwrap();
    other_app.unlock().unwrap();
    let live = crate::wasm::build(&installed, &cache, &cargo, None).unwrap();
    assert_eq!(live.as_ref(), path);
    assert!(matches!(
        other_app.try_lock(),
        Err(fs::TryLockError::WouldBlock)
    ));
    let other = crate::build_wasm(&installed, &temp.path().join("other"), &cache).unwrap();
    assert_ne!(path, other.as_ref());
    drop(live);
    fs::write(installed.join("Cargo.lock"), "version = 4\n").unwrap();
    assert!(crate::build_wasm(&installed, &installed, &cache).is_err());
}

// On success publish the host's JSON; on Err publish the number 1. The
// memory is instantiated before lowering host-call (which writes its result).
const GUEST: &str = r#"(component
  (import "moonframe:provider/host" (instance $host
    (export "host-call" (func (param "capability" string) (param "method" string)
      (param "args" string) (result (result string (error string)))))))
  (alias export $host "host-call" (func $call))
  (core module $mem
    (memory (export "memory") 1)
    (global $heap (mut i32) (i32.const 4096))
    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
      (local $old i32) (local.set $old (global.get $heap))
      (global.set $heap (i32.add (global.get $heap) (local.get 3))) (local.get $old)))
  (core instance $mem (instantiate $mem))
  (alias core export $mem "memory" (core memory $memory))
  (alias core export $mem "realloc" (core func $realloc))
  (core func $call (canon lower (func $call) (memory $memory) (realloc $realloc)))
  (core module $guest
    (import "mem" "memory" (memory 1))
    (import "host" "call" (func $call (param i32 i32 i32 i32 i32 i32 i32)))
    (data (i32.const 100) "acme.entities")
    (data (i32.const 120) "echo")
    (data (i32.const 128) "{\22id\22:42}")
    (data (i32.const 150) "1")
    (func (export "start") (param i32 i32) (result i32) (i32.const 0))
    (func (export "tick") (result i32)
      (call $call (i32.const 100) (i32.const 13) (i32.const 120) (i32.const 4)
        (i32.const 128) (i32.const 9) (i32.const 16))
      (i32.store (i32.const 32) (i32.const 1))
      (if (i32.load (i32.const 16))
        (then (i32.store (i32.const 36) (i32.const 150)) (i32.store (i32.const 40) (i32.const 1)))
        (else (i32.store (i32.const 36) (i32.load (i32.const 20))) (i32.store (i32.const 40) (i32.load (i32.const 24)))))
      (i32.const 32))
    (func (export "receive") (param i32 i32) (result i32) (i32.const 48)))
  (core instance $guest (instantiate $guest
    (with "mem" (instance $mem))
    (with "host" (instance (export "call" (func $call))))))
  (func (export "start") (param "settings" string) (result (result (error string)))
    (canon lift (core func $guest "start") (memory $memory) (realloc $realloc)))
  (func (export "tick") (result (option string))
    (canon lift (core func $guest "tick") (memory $memory) (realloc $realloc)))
  (func (export "receive") (param "message" string) (result (option string))
    (canon lift (core func $guest "receive") (memory $memory) (realloc $realloc))))"#;

struct Echo {
    seen: mpsc::SyncSender<Caller>,
    large: bool,
}
impl HostCapability for Echo {
    fn call(&self, who: &Caller, method: &str, args: &str) -> Result<String, String> {
        assert_eq!(method, "echo");
        self.seen.send(who.clone()).unwrap();
        Ok(if self.large {
            format!("\"{}\"", "x".repeat(100))
        } else {
            args.to_owned()
        })
    }
}

#[test]
fn wasm_host_call_checks_declarations_and_supplies_loader_identity() {
    for mode in ["roundtrip", "undeclared", "args", "result", "timeout"] {
        let declared = mode != "undeclared";
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("notes/provider");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("provider.wasm"), GUEST).unwrap();
        fs::write(
            dir.join("provider.toml"),
            format!(
                "kind = 'wasm'\ninterval = 60\ncapabilities = {}",
                if declared {
                    "['acme.entities']"
                } else {
                    "[]"
                }
            ),
        )
        .unwrap();
        let entries = Entries::default();
        entries
            .add_root("acme", root.path(), RootPolicy::default())
            .unwrap();
        entries
            .add_entry("acme", "notes", dir.parent().unwrap())
            .unwrap();
        // A zero-capacity send keeps the timeout handler blocked until the guest
        // publishes its error. Other modes must be able to return immediately.
        let (seen, calls) = mpsc::sync_channel(if mode == "timeout" {
            0
        } else {
            1
        });
        let mut capabilities = Capabilities::default();
        if mode == "args" {
            capabilities.limits.max_bytes = 8;
        }
        if mode == "result" {
            capabilities.limits.max_bytes = 32;
        }
        if mode == "timeout" {
            capabilities.limits.timeout = Duration::from_millis(10);
        }
        capabilities
            .capability("acme.entities", Echo {
                seen,
                large: mode == "result",
            })
            .unwrap();
        let (send, receive) = mpsc::channel();
        let mut providers = Providers::start_configured(
            entries.apply(root.path().into()),
            root.path().join("build"),
            Arc::new(move |e| {
                // How a run stands is `run_state_tests`' to check.
                if !matches!(e, Event::State { .. }) {
                    let _ = send.send(e);
                }
            }),
            Default::default(),
            None,
            ProviderOptions {
                capabilities,
                ..Default::default()
            },
        );
        let event = receive.recv_timeout(Duration::from_secs(20)).unwrap();
        match event {
            Event::Published { provider, data } => {
                assert_eq!(provider, "acme:notes");
                assert_eq!(
                    data,
                    if mode == "roundtrip" {
                        crate::from_json(&serde_json::json!({"id":42})).unwrap()
                    } else {
                        Data::Integer(1)
                    },
                    "{mode}"
                );
            },
            other => panic!("{other:?}"),
        }
        if declared && mode != "args" {
            assert_eq!(
                calls.recv_timeout(Duration::from_secs(20)).unwrap(),
                Caller {
                    provider: "acme:notes".into(),
                    folder: dir.clone(),
                    root: root.path().to_owned(),
                    namespace: Some("acme".into()),
                    capabilities: vec!["acme.entities".into()]
                },
                "{mode}"
            );
        }
        providers.shutdown();
        assert!(calls.try_recv().is_err(), "unexpected host call in {mode}");
    }
}
