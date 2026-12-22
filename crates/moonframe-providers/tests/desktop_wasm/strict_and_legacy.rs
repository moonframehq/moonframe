//! Absence/denial, strict bounded JSON, legacy WIT world compatibility, and
//! hot-path benchmark tests for `desktop.objects` and `desktop.actions`.

use {
    super::*,
    moonframe_providers::{
        Capabilities, Event, Manifest, Natives, ProviderOptions, Providers,
        desktop::{
            ACTIONS_CAPABILITY, CONTROL_LIMIT, DesktopBinding, DesktopCapabilities,
            OBJECTS_CAPABILITY,
        },
    },
};

#[test]
fn absence_undeclared_unregistered_and_unauthorized_denials() {
    let root = tempfile::tempdir().unwrap();

    // 1. Unregistered desktop capabilities fail manifest validation cleanly.
    let unreg = write_prebuilt_entry(
        root.path(),
        "unreg",
        &[OBJECTS_CAPABILITY],
        "[settings]\nobject = 'obj-fixture'\n",
    );
    let err = Manifest::load("acme:unreg", &unreg).unwrap_err();
    assert!(
        err.to_string()
            .contains("unknown capability `desktop.objects`"),
        "{err}"
    );

    // 2. Desktop absent (`DesktopCapabilities::unavailable`) returns typed `unavailable`.
    let mut absent_caps = Capabilities::default();
    absent_caps
        .register_desktop(DesktopCapabilities::unavailable())
        .unwrap();
    write_prebuilt_entry(
        root.path(),
        "absent",
        &[OBJECTS_CAPABILITY, ACTIONS_CAPABILITY],
        "[settings]\nobject = 'obj-fixture'\n",
    );
    let (mut providers, events) = start_entry_providers(root.path(), "absent", absent_caps);
    send_cmd(&mut providers, "acme:absent", json!({"cmd": "describe"}));
    assert_eq!(next_published(&events)["last"]["code"], "unavailable");
    send_cmd(&mut providers, "acme:absent", json!({"cmd": "discover"}));
    assert_eq!(next_published(&events)["last"]["code"], "unavailable");
    providers.shutdown();

    // 3. Unauthorized caller (manifest lists both, host binder returns None) -> `denied`.
    let mut denied_caps = Capabilities::default();
    denied_caps
        .register_desktop(DesktopCapabilities::new(|_| None))
        .unwrap();
    write_prebuilt_entry(
        root.path(),
        "unauth",
        &[OBJECTS_CAPABILITY, ACTIONS_CAPABILITY],
        "[settings]\nobject = 'obj-fixture'\n",
    );
    let (mut providers, events) = start_entry_providers(root.path(), "unauth", denied_caps);
    send_cmd(&mut providers, "acme:unauth", json!({"cmd": "describe"}));
    assert_eq!(next_published(&events)["last"]["code"], "denied");
    send_cmd(&mut providers, "acme:unauth", json!({"cmd": "discover"}));
    assert_eq!(next_published(&events)["last"]["code"], "denied");
    providers.shutdown();

    // 4. Undeclared capability: manifest declares only `desktop.objects`, calling `desktop.actions`
    // fails at loader dispatch with WIT Err before entering the host handler.
    let registry = Registry::new();
    let source = Arc::new(BytesSource::wav("Solo.wav", vec![1]).unwrap());
    let object = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let mut partial_caps = Capabilities::default();
    partial_caps
        .register_desktop(DesktopCapabilities::new(move |_| {
            let mut binding = DesktopBinding::new(registry.client());
            binding
                .bind_object("obj-fixture", &registry, object.clone(), source.clone())
                .ok()?;
            Some(binding)
        }))
        .unwrap();
    write_prebuilt_entry(
        root.path(),
        "objects-only",
        &[OBJECTS_CAPABILITY],
        "[settings]\nobject = 'obj-fixture'\n",
    );
    let (mut providers, events) = start_entry_providers(root.path(), "objects-only", partial_caps);
    send_cmd(
        &mut providers,
        "acme:objects-only",
        json!({"cmd": "describe"}),
    );
    assert_eq!(next_published(&events)["last"]["ok"], true);
    send_cmd(
        &mut providers,
        "acme:objects-only",
        json!({"cmd": "discover"}),
    );
    let undeclared = next_published(&events);
    assert_eq!(undeclared["last"]["ok"], false);
    assert!(
        undeclared["last"]["host_error"]
            .as_str()
            .unwrap_or("")
            .contains("undeclared capability `desktop.actions`"),
        "{undeclared}"
    );
    providers.shutdown();
}

/// WAT guest that invokes `host-call` with exact raw bytes and publishes either
/// the raw JSON response or `"wit-err"` on WIT `Err`.
fn raw_call_wat(capability: &str, method: &str, raw_args: &str) -> String {
    let esc = |s: &str| {
        s.replace('\\', "\\\\")
            .replace('"', "\\22")
            .replace('\n', "\\0a")
    };
    let cap_off = 100usize;
    let meth_off = cap_off + capability.len() + 16;
    let args_off = meth_off + method.len() + 16;
    let pages = ((args_off + raw_args.len() + 65536) / 65536).max(2);
    format!(
        r#"(component
          (import "moonframe:provider/host" (instance $host
            (export "host-call" (func (param "capability" string) (param "method" string)
              (param "args" string) (result (result string (error string)))))))
          (alias export $host "host-call" (func $call))
          (core module $mem
            (memory (export "memory") {pages})
            (global $heap (mut i32) (i32.const {heap}))
            (func (export "realloc") (param i32 i32 i32 i32) (result i32)
              (local $old i32) (local.set $old (global.get $heap))
              (global.set $heap (i32.add (global.get $heap) (local.get 3))) (local.get $old)))
          (core instance $mem (instantiate $mem))
          (alias core export $mem "memory" (core memory $memory))
          (alias core export $mem "realloc" (core func $realloc))
          (core func $call (canon lower (func $call) (memory $memory) (realloc $realloc)))
          (core module $guest
            (import "mem" "memory" (memory {pages}))
            (import "host" "call" (func $call (param i32 i32 i32 i32 i32 i32 i32)))
            (data (i32.const 60) "\22wit-err\22")
            (data (i32.const {cap_off}) "{cap}")
            (data (i32.const {meth_off}) "{meth}")
            (data (i32.const {args_off}) "{args}")
            (func (export "start") (param i32 i32) (result i32) (i32.const 0))
            (func (export "tick") (result i32)
              (call $call
                (i32.const {cap_off}) (i32.const {cap_len})
                (i32.const {meth_off}) (i32.const {meth_len})
                (i32.const {args_off}) (i32.const {args_len})
                (i32.const 16))
              (i32.store (i32.const 32) (i32.const 1))
              (if (i32.load (i32.const 16))
                (then
                  (i32.store (i32.const 36) (i32.const 60))
                  (i32.store (i32.const 40) (i32.const 9)))
                (else
                  (i32.store (i32.const 36) (i32.load (i32.const 20)))
                  (i32.store (i32.const 40) (i32.load (i32.const 24)))))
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
            (canon lift (core func $guest "receive") (memory $memory) (realloc $realloc))))"#,
        heap = args_off + raw_args.len() + 1024,
        cap = esc(capability),
        cap_len = capability.len(),
        meth = esc(method),
        meth_len = method.len(),
        args = esc(raw_args),
        args_len = raw_args.len(),
    )
}

#[test]
fn strict_bounded_serialization_rejects_duplicate_keys_unknown_fields_bad_version_and_oversized() {
    let registry = Registry::new();
    let object_ok = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let object_big = ObjectRef::wav("cabinet", "fs", "2").unwrap();
    let source_ok = Arc::new(BytesSource::wav("Small.wav", vec![1]).unwrap());
    let source_big = Arc::new(OversizedSource);

    let make_caps = || {
        let mut caps = Capabilities::default();
        let registry = registry.clone();
        let object_ok = object_ok.clone();
        let object_big = object_big.clone();
        let source_ok = source_ok.clone();
        let source_big = source_big.clone();
        caps.register_desktop(DesktopCapabilities::new(move |_| {
            let mut binding = DesktopBinding::new(registry.client());
            binding
                .bind_object("obj-ok", &registry, object_ok.clone(), source_ok.clone())
                .ok()?;
            binding
                .bind_object("obj-big", &registry, object_big.clone(), source_big.clone())
                .ok()?;
            Some(binding)
        }))
        .unwrap();
        caps
    };

    let cases: &[(&str, &str, &str, Value)] = &[
        (
            OBJECTS_CAPABILITY,
            "describe",
            r#"{"v":1,"object":"obj-ok","object":"obj-ok"}"#,
            json!({"v": 1, "ok": false, "code": "invalid"}),
        ),
        (
            OBJECTS_CAPABILITY,
            "describe",
            r#"{"v":1,"object":"obj-ok","extra":true}"#,
            json!({"v": 1, "ok": false, "code": "invalid"}),
        ),
        (
            OBJECTS_CAPABILITY,
            "describe",
            r#"{"v":2,"object":"obj-ok"}"#,
            json!({"v": 1, "ok": false, "code": "unsupported"}),
        ),
        (
            OBJECTS_CAPABILITY,
            "describe",
            r#"{"object":"obj-ok"}"#,
            json!({"v": 1, "ok": false, "code": "invalid"}),
        ),
        (
            OBJECTS_CAPABILITY,
            "open",
            r#"{"v":1,"object":"obj-ok"}"#,
            json!({"v": 1, "ok": false, "code": "unsupported"}),
        ),
        (
            OBJECTS_CAPABILITY,
            "describe",
            r#"{"v":1,"object":"obj-big"}"#,
            json!("wit-err"),
        ),
    ];

    for (idx, (cap, method, args, expected)) in cases.iter().enumerate() {
        let root = tempfile::tempdir().unwrap();
        let id = format!("case-{idx}");
        let dir = root.path().join(&id).join("provider");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("provider.wasm"), raw_call_wat(cap, method, args)).unwrap();
        fs::write(
            dir.join("provider.toml"),
            format!("kind = 'wasm'\ninterval = 60\ncapabilities = ['{OBJECTS_CAPABILITY}', '{ACTIONS_CAPABILITY}']\n"),
        )
        .unwrap();
        let (mut providers, events) = start_entry_providers(root.path(), &id, make_caps());
        assert_eq!(next_published(&events), *expected, "case {idx}: {args}");
        providers.shutdown();
    }

    let oversized_args = format!(r#"{{"v":1,"object":"{}"}}"#, "a".repeat(CONTROL_LIMIT + 64));
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("oversized-req/provider");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("provider.wasm"),
        raw_call_wat(OBJECTS_CAPABILITY, "describe", &oversized_args),
    )
    .unwrap();
    fs::write(
        dir.join("provider.toml"),
        format!("kind = 'wasm'\ninterval = 60\ncapabilities = ['{OBJECTS_CAPABILITY}']\n"),
    )
    .unwrap();
    let (mut providers, events) = start_entry_providers(root.path(), "oversized-req", make_caps());
    assert_eq!(next_published(&events), json!("wit-err"));
    providers.shutdown();
}

#[test]
fn legacy_provider_and_stateful_provider_fixtures_load_unchanged() {
    let root = tempfile::tempdir().unwrap();

    let legacy_plain = r#"(component
      (core module $mem
        (memory (export "memory") 1)
        (func (export "realloc") (param i32 i32 i32 i32) (result i32) (i32.const 4096)))
      (core instance $mem (instantiate $mem))
      (alias core export $mem "memory" (core memory $memory))
      (alias core export $mem "realloc" (core func $realloc))
      (core module $guest
        (import "mem" "memory" (memory 1))
        (data (i32.const 100) "{\22legacy\22:true}")
        (func (export "start") (param i32 i32) (result i32) (i32.const 0))
        (func (export "tick") (result i32)
          (i32.store (i32.const 32) (i32.const 1))
          (i32.store (i32.const 36) (i32.const 100))
          (i32.store (i32.const 40) (i32.const 15))
          (i32.const 32))
        (func (export "receive") (param i32 i32) (result i32) (i32.const 48)))
      (core instance $guest (instantiate $guest (with "mem" (instance $mem))))
      (func (export "start") (param "settings" string) (result (result (error string)))
        (canon lift (core func $guest "start") (memory $memory) (realloc $realloc)))
      (func (export "tick") (result (option string))
        (canon lift (core func $guest "tick") (memory $memory) (realloc $realloc)))
      (func (export "receive") (param "message" string) (result (option string))
        (canon lift (core func $guest "receive") (memory $memory) (realloc $realloc))))"#;

    let plain_dir = root.path().join("providers/legacy");
    fs::create_dir_all(&plain_dir).unwrap();
    fs::write(plain_dir.join("provider.wasm"), legacy_plain).unwrap();
    fs::write(
        plain_dir.join("provider.toml"),
        "kind = 'wasm'\ninterval = 60\n",
    )
    .unwrap();

    let legacy_stateful = r#"(component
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
        (global $ptr (mut i32) (i32.const 100))
        (global $len (mut i32) (i32.const 1))
        (data (i32.const 100) "1")
        (data (i32.const 120) "9")
        (func (export "start") (param i32 i32) (result i32) (i32.const 0))
        (func (export "tick") (result i32)
          (i32.store (i32.const 32) (i32.const 1))
          (i32.store (i32.const 36) (global.get $ptr))
          (i32.store (i32.const 40) (global.get $len))
          (i32.const 32))
        (func (export "receive") (param i32 i32) (result i32) (i32.const 48))
        (func (export "save") (result i32)
          (i32.store (i32.const 64) (i32.const 1))
          (i32.store (i32.const 68) (i32.const 120))
          (i32.store (i32.const 72) (i32.const 1))
          (i32.const 64))
        (func (export "restore") (param i32 i32) (result i32)
          (global.set $ptr (local.get 0))
          (global.set $len (local.get 1))
          (i32.const 0)))
      (core instance $guest (instantiate $guest (with "mem" (instance $mem))))
      (func (export "start") (param "settings" string) (result (result (error string)))
        (canon lift (core func $guest "start") (memory $memory) (realloc $realloc)))
      (func (export "tick") (result (option string))
        (canon lift (core func $guest "tick") (memory $memory) (realloc $realloc)))
      (func (export "receive") (param "message" string) (result (option string))
        (canon lift (core func $guest "receive") (memory $memory) (realloc $realloc)))
      (func (export "save") (result (option string))
        (canon lift (core func $guest "save") (memory $memory) (realloc $realloc)))
      (func (export "restore") (param "state" string) (result (result (error string)))
        (canon lift (core func $guest "restore") (memory $memory) (realloc $realloc))))"#;

    let stateful_dir = root.path().join("providers/stateful");
    fs::create_dir_all(&stateful_dir).unwrap();
    fs::write(stateful_dir.join("provider.wasm"), legacy_stateful).unwrap();
    fs::write(
        stateful_dir.join("provider.toml"),
        "kind = 'wasm'\ninterval = 60\n",
    )
    .unwrap();

    let (send, events) = mpsc::channel();
    let mut providers = Providers::start_configured(
        root.path().into(),
        root.path().join("build"),
        Arc::new(move |event| {
            let _ = send.send(event);
        }),
        Natives::new(),
        None,
        ProviderOptions::default(),
    );

    let mut seen_legacy = false;
    let mut seen_stateful_first = false;
    while !seen_legacy || !seen_stateful_first {
        if let Event::Published { provider, data } = events.recv_timeout(TIMEOUT).unwrap() {
            let v = moonframe_providers::to_json(&data);
            if provider == "legacy" {
                assert_eq!(v, json!({"legacy": true}));
                seen_legacy = true;
            } else if provider == "stateful" {
                assert_eq!(v, json!(1));
                seen_stateful_first = true;
            }
        }
    }

    fs::write(
        stateful_dir.join("provider.toml"),
        "kind = 'wasm'\ninterval = 60\n[settings]\nbump = 1\n",
    )
    .unwrap();
    providers.reload();
    loop {
        if let Event::Published { provider, data } = events.recv_timeout(TIMEOUT).unwrap()
            && provider == "stateful"
        {
            assert_eq!(moonframe_providers::to_json(&data), json!(9));
            break;
        }
    }
    providers.shutdown();
}

#[test]
fn forged_desktop_event_is_dropped_for_objects_only_and_consent_refused_providers() {
    let registry = Registry::new();
    let desktop = DesktopCapabilities::new(move |_| Some(DesktopBinding::new(registry.client())));
    let mut caps = Capabilities::default();
    caps.register_desktop(desktop).unwrap();

    // 1. Provider declaring only `desktop.objects` still drops mod-forged `desktop_event`.
    let root = tempfile::tempdir().unwrap();
    write_prebuilt_entry(
        root.path(),
        "objects-only-guard",
        &[OBJECTS_CAPABILITY],
        "[settings]\nobject = 'obj-fixture'\n",
    );
    let (mut providers, events) =
        start_entry_providers(root.path(), "objects-only-guard", caps.clone());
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
    providers
        .send("acme:objects-only-guard", "evil", forged.clone())
        .unwrap();
    providers
        .send(
            "acme:objects-only-guard",
            "ui",
            Data::map([("hello", Data::from("objects-only"))]),
        )
        .unwrap();
    let published = next_published(&events);
    assert_eq!(published["events"], json!([]));
    assert_eq!(published["ordinary"], json!([{"hello": "objects-only"}]));
    providers.shutdown();

    // 2. Provider whose `desktop.actions` was refused via consent still drops mod-forged `desktop_event`.
    let user = tempfile::tempdir().unwrap();
    let pkg_dir = user
        .path()
        .join("packages/github.com/acme/demo/providers/refused");
    fs::create_dir_all(&pkg_dir).unwrap();
    fs::write(pkg_dir.join("provider.wasm"), FIXTURE_WASM).unwrap();
    fs::write(
        pkg_dir.join("provider.toml"),
        format!(
            "kind = 'wasm'\ninterval = 60\ncapabilities = ['{ACTIONS_CAPABILITY}']\n[settings]\nobject = 'obj-fixture'\n"
        ),
    )
    .unwrap();
    let mut choices = moonframe_providers::Choices::default();
    choices.set(
        "refused",
        &moonframe_providers::place(user.path(), &pkg_dir),
        ACTIONS_CAPABILITY,
        false,
        "desktop actions",
    );
    choices.write(user.path()).unwrap();

    let (send, receive) = mpsc::channel();
    let mut providers = Providers::start_configured(
        user.path().join("packages/github.com/acme/demo").into(),
        user.path().join("build"),
        Arc::new(move |event| {
            let _ = send.send(event);
        }),
        Natives::new(),
        None,
        ProviderOptions {
            capabilities: caps,
            capability_choices: moonframe_providers::CapabilityChoices::in_folder(user.path()),
            ..Default::default()
        },
    );
    // Consent stripped `desktop.actions`, so calls fail as undeclared.
    send_cmd(&mut providers, "refused", json!({"cmd": "discover"}));
    let denied = next_published(&receive);
    assert!(
        denied["last"]["host_error"]
            .as_str()
            .unwrap_or("")
            .contains("undeclared capability `desktop.actions`"),
        "{denied}"
    );
    // Mod-forged `desktop_event` must STILL be dropped before reaching `receive`.
    providers.send("refused", "evil", forged).unwrap();
    providers
        .send(
            "refused",
            "ui",
            Data::map([("hello", Data::from("refused-ok"))]),
        )
        .unwrap();
    let published = next_published(&receive);
    assert_eq!(published["events"], json!([]));
    assert_eq!(published["ordinary"], json!([{"hello": "refused-ok"}]));
    providers.shutdown();
}

#[test]
fn large_offer_list_roundtrips_and_over_node_limit_response_is_rejected_on_host() {
    struct Noop;
    impl CommandHandler for Noop {
        fn start(&self, _: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
            reporter.running();
            reporter.complete();
            Ok(())
        }
    }

    struct ManyRepsSource;
    impl ObjectSource for ManyRepsSource {
        fn describe(&self, _: &DescribePermit) -> Result<Description, Error> {
            Ok(Description {
                label: "many".into(),
                representations: (0..8200).map(|_| "a".to_owned()).collect(),
            })
        }

        fn open(&self, _: ReadOnce) -> Result<moonframe_desktop::BoundedReader, Error> {
            moonframe_desktop::BoundedReader::new(vec![1])
        }
    }

    // 450 offers (~56 KiB < 64 KiB, ~2,255 JSON values > old 2,048 cap) must round-trip cleanly.
    let registry = Registry::new();
    let handler = Arc::new(Noop);
    let mut registrations = Vec::with_capacity(450);
    for i in 0..450 {
        let mut spec = CommandSpec::play_wav();
        spec.id = moonframe_desktop::CommandId::new(format!("c{i}")).unwrap();
        spec.title_key = format!("t{i}");
        registrations.push(registry.register("p", spec, handler.clone()).unwrap());
    }
    let regs = Arc::new(registrations);
    let source = Arc::new(BytesSource::wav("Many.wav", vec![1]).unwrap());
    let object = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let many_reps_object = ObjectRef::wav("cabinet", "fs", "2").unwrap();
    let many_reps_source = Arc::new(ManyRepsSource);

    let desktop = DesktopCapabilities::new({
        let registry = registry.clone();
        let regs = regs.clone();
        let source = source.clone();
        let object = object.clone();
        let many_reps_object = many_reps_object.clone();
        let many_reps_source = many_reps_source.clone();
        move |_| {
            let client = registry.client();
            let mut binding = DesktopBinding::new(client.clone());
            binding
                .bind_object("obj-fixture", &registry, object.clone(), source.clone())
                .ok()?;
            binding
                .bind_object(
                    "obj-many-reps",
                    &registry,
                    many_reps_object.clone(),
                    many_reps_source.clone(),
                )
                .ok()?;
            for reg in regs.iter() {
                let grant = registry
                    .offer(&client, reg, object.clone(), source.clone())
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
        "parity",
        &[OBJECTS_CAPABILITY, ACTIONS_CAPABILITY],
        "[settings]\nobject = 'obj-fixture'\n",
    );
    let (mut providers, events) = start_entry_providers(root.path(), "parity", caps);

    send_cmd(&mut providers, "acme:parity", json!({"cmd": "discover"}));
    let discovered = next_published(&events);
    assert_eq!(discovered["last"]["ok"], true, "{discovered}");
    assert_eq!(discovered["last"]["value"].as_array().unwrap().len(), 450);

    // 8,200 tiny representations (< 64 KiB, > MAX_NODES 8,192) is rejected on the host side too.
    send_cmd(
        &mut providers,
        "acme:parity",
        json!({"cmd": "describe", "object": "obj-many-reps"}),
    );
    let too_many = next_published(&events);
    assert_eq!(too_many["last"]["ok"], false, "{too_many}");
    assert!(
        too_many["last"]["host_error"]
            .as_str()
            .unwrap_or("")
            .contains("JSON limits"),
        "{too_many}"
    );
    providers.shutdown();
}

#[test]
fn native_worker_exit_and_panic_detach_desktop_even_with_surviving_handle() {
    use {
        moonframe_desktop::BoundedReader,
        moonframe_providers::native::{Handle, Native},
        std::{sync::atomic::AtomicBool, thread},
    };

    struct TrackedSource {
        inner: BytesSource,
        dropped: Arc<AtomicBool>,
    }
    impl Drop for TrackedSource {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::Release);
        }
    }
    impl ObjectSource for TrackedSource {
        fn describe(&self, permit: &DescribePermit) -> Result<Description, Error> {
            self.inner.describe(permit)
        }

        fn open(&self, permit: ReadOnce) -> Result<BoundedReader, Error> {
            self.inner.open(permit)
        }
    }

    struct HoldReporter {
        reporters: Arc<Mutex<Vec<Reporter>>>,
    }
    impl CommandHandler for HoldReporter {
        fn start(&self, _: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
            reporter.running();
            self.reporters.lock().unwrap().push(reporter);
            Ok(())
        }
    }

    struct LeakingNative {
        leaked: Arc<Mutex<Option<Handle>>>,
    }
    impl Native for LeakingNative {
        fn start(&mut self, host: &Handle) -> Result<(), String> {
            *self.leaked.lock().unwrap() = Some(host.clone());
            // Bind objects, discover, invoke, and start a watch so objects,
            // grants and watches are all active in the desktop session.
            let desc = host.host_call(
                OBJECTS_CAPABILITY,
                "describe",
                r#"{"v":1,"object":"obj-tracked"}"#,
            )?;
            let desc_v: Value = serde_json::from_str(&desc).unwrap();
            assert_eq!(desc_v["ok"], true, "{desc}");

            let disc = host.host_call(
                ACTIONS_CAPABILITY,
                "discover",
                r#"{"v":1,"object":"obj-tracked"}"#,
            )?;
            let disc_v: Value = serde_json::from_str(&disc).unwrap();
            assert_eq!(disc_v["ok"], true, "{disc}");
            let offer = disc_v["value"]["offers"][0]["offer"]
                .as_str()
                .unwrap()
                .to_owned();

            let inv = host.host_call(
                ACTIONS_CAPABILITY,
                "invoke",
                &json!({"v": 1, "request": "req-native-1", "offer": offer, "object": "obj-tracked"})
                    .to_string(),
            )?;
            let inv_v: Value = serde_json::from_str(&inv).unwrap();
            assert_eq!(inv_v["ok"], true, "{inv}");
            let op = inv_v["value"]["op"].as_str().unwrap().to_owned();

            let watch = host.host_call(
                ACTIONS_CAPABILITY,
                "watch",
                &json!({"v": 1, "op": op, "after": "0"}).to_string(),
            )?;
            let watch_v: Value = serde_json::from_str(&watch).unwrap();
            assert_eq!(watch_v["ok"], true, "{watch}");

            host.publish(Data::map([("ready", Data::Bool(true))]));
            Ok(())
        }

        fn needs_tick(&self) -> bool {
            false
        }

        fn tick(&mut self, _: &Handle) {}

        fn receive(&mut self, _: &Handle, _: &str, message: Data) {
            if message.get("cmd").and_then(Data::as_str) == Some("panic") {
                panic!("simulated worker panic");
            }
        }
    }

    let run_case = |trigger_panic: bool| {
        let registry = Registry::new();
        let reporters = Arc::new(Mutex::new(Vec::new()));
        let reg = Arc::new(
            registry
                .register(
                    "player",
                    CommandSpec::play_wav(),
                    Arc::new(HoldReporter {
                        reporters: reporters.clone(),
                    }),
                )
                .unwrap(),
        );
        let source_dropped = Arc::new(AtomicBool::new(false));
        let object = ObjectRef::wav("cabinet", "fs", "1").unwrap();
        let desktop = DesktopCapabilities::new({
            let registry = registry.clone();
            let reg = reg.clone();
            let source_dropped = source_dropped.clone();
            let object = object.clone();
            move |_| {
                let source = Arc::new(TrackedSource {
                    inner: BytesSource::wav("Track.wav", vec![1, 2, 3, 4]).unwrap(),
                    dropped: source_dropped.clone(),
                });
                let client = registry.client();
                let mut binding = DesktopBinding::new(client.clone());
                binding
                    .bind_object("obj-tracked", &registry, object.clone(), source.clone())
                    .ok()?;
                let grant = registry.offer(&client, &reg, object.clone(), source).ok()?;
                binding.keep_grant(grant);
                Some(binding)
            }
        });
        let mut caps = Capabilities::default();
        caps.register_desktop(desktop).unwrap();

        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("providers/leaker");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("provider.toml"),
            format!(
                "kind = 'native'\nstart = 'always'\ncapabilities = ['{OBJECTS_CAPABILITY}', '{ACTIONS_CAPABILITY}']\n"
            ),
        )
        .unwrap();

        let leaked: Arc<Mutex<Option<Handle>>> = Arc::new(Mutex::new(None));
        let mut natives = Natives::new();
        natives.insert(
            "leaker".into(),
            Arc::new({
                let leaked = leaked.clone();
                move || {
                    Box::new(LeakingNative {
                        leaked: leaked.clone(),
                    })
                }
            }),
        );

        let (tx, rx) = mpsc::channel();
        let mut providers = Providers::start_configured(
            moonframe_core::Roots::new(vec![root.path().to_path_buf()]),
            root.path().join("build"),
            Arc::new(move |event| {
                let _ = tx.send(event);
            }),
            natives,
            None,
            ProviderOptions {
                capabilities: caps,
                ..Default::default()
            },
        );

        let ready = next_published(&rx);
        assert_eq!(ready["ready"], true, "{ready}");
        assert!(!source_dropped.load(Ordering::Acquire));
        let surviving_handle = leaked.lock().unwrap().take().unwrap();

        if trigger_panic {
            providers
                .send("leaker", "ui", Data::map([("cmd", Data::from("panic"))]))
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                assert!(!left.is_zero(), "timed out waiting for Event::Failed");
                if let Ok(Event::Failed { provider, .. }) = rx.recv_timeout(left)
                    && provider == "leaker"
                {
                    break;
                }
            }
            // Desktop binding (including TrackedSource) must already be dropped
            // on worker panic even though `surviving_handle` and `providers` are alive.
            assert!(
                source_dropped.load(Ordering::Acquire),
                "desktop binding outlived panicked native worker"
            );
            let err = surviving_handle
                .host_call(
                    OBJECTS_CAPABILITY,
                    "describe",
                    r#"{"v":1,"object":"obj-tracked"}"#,
                )
                .unwrap_err();
            assert!(err.contains("stopping"), "{err}");
            providers.shutdown();
        } else {
            providers.shutdown();
            // Wait briefly for the worker thread to exit after shutdown wake.
            let deadline = Instant::now() + Duration::from_secs(5);
            while !source_dropped.load(Ordering::Acquire) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            assert!(
                source_dropped.load(Ordering::Acquire),
                "desktop binding outlived stopped native worker"
            );
            let err = surviving_handle
                .host_call(
                    OBJECTS_CAPABILITY,
                    "describe",
                    r#"{"v":1,"object":"obj-tracked"}"#,
                )
                .unwrap_err();
            assert!(err.contains("stopping"), "{err}");
        }

        // Dropping the surviving handle last must stay safe and idempotent.
        drop(surviving_handle);
        reporters.lock().unwrap().clear();
    };

    run_case(true);
    run_case(false);
}

#[test]
#[ignore = "hot-path measurement run explicitly for PR 07"]
fn desktop_wasm_host_call_bench() {
    let registry = Registry::new();
    let source = Arc::new(BytesSource::wav("Bench.wav", vec![1, 2, 3, 4]).unwrap());
    let object = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let desktop = DesktopCapabilities::new({
        let registry = registry.clone();
        let source = source.clone();
        let object = object.clone();
        move |_| {
            let mut binding = DesktopBinding::new(registry.client());
            binding
                .bind_object("obj-fixture", &registry, object.clone(), source.clone())
                .ok()?;
            Some(binding)
        }
    });
    let mut caps = Capabilities::default();
    caps.register_desktop(desktop).unwrap();

    let root = tempfile::tempdir().unwrap();
    write_prebuilt_entry(
        root.path(),
        "bench",
        &[OBJECTS_CAPABILITY, ACTIONS_CAPABILITY],
        "[settings]\nobject = 'obj-fixture'\n",
    );
    let cold_start = Instant::now();
    let (mut providers, events) = start_entry_providers(root.path(), "bench", caps);
    send_cmd(&mut providers, "acme:bench", json!({"cmd": "describe"}));
    assert_eq!(next_published(&events)["last"]["ok"], true);
    let cold_ms = cold_start.elapsed().as_secs_f64() * 1000.0;

    let mut samples_us = Vec::with_capacity(200);
    for _ in 0..200 {
        let t0 = Instant::now();
        send_cmd(&mut providers, "acme:bench", json!({"cmd": "describe"}));
        assert_eq!(next_published(&events)["last"]["ok"], true);
        samples_us.push(t0.elapsed().as_secs_f64() * 1_000_000.0);
    }
    samples_us.sort_by(|a, b| a.total_cmp(b));
    let pct = |p: f64| samples_us[((samples_us.len() - 1) as f64 * p) as usize];
    println!(
        "desktop.objects.describe (prebuilt wasm): cold={cold_ms:.2}ms warm_p50={:.1}us warm_p95={:.1}us warm_p99={:.1}us",
        pct(0.50),
        pct(0.95),
        pct(0.99),
    );
    providers.shutdown();
}
