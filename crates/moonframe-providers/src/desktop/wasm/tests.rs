//! Unit regression tests for desktop Wasm capability concurrency and watch
//! lifecycle boundaries (loss of reporter and unload/revoke bind races).

use {
    super::*,
    moonframe_desktop::{
        AdmittedInput, BytesSource, CommandHandler, CommandSpec, DescribePermit, Description,
        ObjectRef, ObjectSource, ReadOnce, Registry, Reporter,
    },
    std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::Duration,
    },
};

struct TrackedSource {
    dropped: Arc<AtomicBool>,
}

impl Drop for TrackedSource {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::Release);
    }
}

impl ObjectSource for TrackedSource {
    fn describe(&self, _: &DescribePermit) -> Result<Description, Error> {
        Ok(Description::wav("Tracked.wav"))
    }

    fn open(&self, _: ReadOnce) -> Result<moonframe_desktop::BoundedReader, Error> {
        moonframe_desktop::BoundedReader::new(vec![1, 2, 3])
    }
}

fn test_caller() -> Caller {
    Caller {
        provider: "acme:race".into(),
        folder: "/tmp/race".into(),
        root: "/tmp".into(),
        namespace: Some("acme".into()),
        capabilities: vec![OBJECTS_CAPABILITY.into(), ACTIONS_CAPABILITY.into()],
    }
}

fn test_dispatch(epoch: u64) -> (DispatchContext, mpsc::Receiver<crate::Message>) {
    let (inbox, rx) = mpsc::channel();
    (
        DispatchContext {
            epoch,
            stop: Arc::new(AtomicBool::new(false)),
            alive: Arc::new(AtomicBool::new(true)),
            inbox,
        },
        rx,
    )
}

#[test]
fn ensure_session_does_not_leak_binding_when_unload_races_with_bind() {
    let registry = Registry::new();
    let object = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let dropped = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release_rx = Mutex::new(release_rx);

    let desktop = DesktopCapabilities::new({
        let registry = registry.clone();
        let object = object.clone();
        let dropped = dropped.clone();
        move |_| {
            let _ = entered_tx.send(());
            release_rx.lock().unwrap().recv().unwrap();
            let mut binding = DesktopBinding::new(registry.client());
            binding
                .bind_object(
                    "obj-1",
                    &registry,
                    object.clone(),
                    Arc::new(TrackedSource {
                        dropped: dropped.clone(),
                    }),
                )
                .ok()?;
            Some(binding)
        }
    });

    let (dispatch, _rx) = test_dispatch(77);
    let caller = test_caller();
    let state = desktop.state.clone();
    let worker_dispatch = dispatch.clone();
    let handle = thread::spawn(move || {
        state
            .call_objects(
                &caller,
                Some(&worker_dispatch),
                "describe",
                r#"{"v":1,"object":"obj-1"}"#,
            )
            .unwrap()
    });

    // Wait until bind() is running outside the lock, then simulate unload.
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    dispatch.alive.store(false, Ordering::Release);
    desktop.state.detach(dispatch.epoch);
    release_tx.send(()).unwrap();

    let response = handle.join().unwrap();
    assert_eq!(response, r#"{"v":1,"ok":false,"code":"unavailable"}"#);
    assert!(
        desktop.state.instances.lock().unwrap().is_empty(),
        "detached epoch binding leaked into instances map"
    );
    assert!(
        dropped.load(Ordering::Acquire),
        "binding source was not dropped on unload race"
    );
}

#[test]
fn ensure_session_does_not_leak_binding_when_revoke_all_races_with_bind() {
    let registry = Registry::new();
    let object = ObjectRef::wav("cabinet", "fs", "1").unwrap();
    let dropped = Arc::new(AtomicBool::new(false));
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release_rx = Mutex::new(release_rx);

    let desktop = DesktopCapabilities::new({
        let registry = registry.clone();
        let object = object.clone();
        let dropped = dropped.clone();
        move |_| {
            let _ = entered_tx.send(());
            release_rx.lock().unwrap().recv().unwrap();
            let mut binding = DesktopBinding::new(registry.client());
            binding
                .bind_object(
                    "obj-1",
                    &registry,
                    object.clone(),
                    Arc::new(TrackedSource {
                        dropped: dropped.clone(),
                    }),
                )
                .ok()?;
            Some(binding)
        }
    });

    let (dispatch, _rx) = test_dispatch(78);
    let caller = test_caller();
    let state = desktop.state.clone();
    let worker_dispatch = dispatch.clone();
    let handle = thread::spawn(move || {
        state
            .call_objects(
                &caller,
                Some(&worker_dispatch),
                "describe",
                r#"{"v":1,"object":"obj-1"}"#,
            )
            .unwrap()
    });

    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    desktop.revoke_all();
    release_tx.send(()).unwrap();

    let response = handle.join().unwrap();
    assert_eq!(response, r#"{"v":1,"ok":false,"code":"unavailable"}"#);
    assert!(
        desktop.state.instances.lock().unwrap().is_empty(),
        "revoked binding leaked into instances map"
    );
    assert!(
        dropped.load(Ordering::Acquire),
        "binding source was not dropped on revoke_all race"
    );
}

#[test]
fn dropped_reporter_unknown_event_stays_valid_after_watcher_exits() {
    struct Hold(mpsc::Sender<Reporter>);
    impl CommandHandler for Hold {
        fn start(&self, _: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
            let _ = self.0.send(reporter);
            Ok(())
        }
    }

    let registry = Registry::new();
    let (rep_tx, rep_rx) = mpsc::channel();
    let reg = Arc::new(
        registry
            .register("player", CommandSpec::play_wav(), Arc::new(Hold(rep_tx)))
            .unwrap(),
    );
    let source = Arc::new(BytesSource::wav("Abandoned.wav", vec![1, 2, 3]).unwrap());
    let object = ObjectRef::wav("cabinet", "fs", "1").unwrap();

    let desktop = DesktopCapabilities::new({
        let registry = registry.clone();
        let reg = reg.clone();
        let source = source.clone();
        let object = object.clone();
        move |_| {
            let client = registry.client();
            let mut binding = DesktopBinding::new(client.clone());
            binding
                .bind_object("obj-1", &registry, object.clone(), source.clone())
                .ok()?;
            let grant = registry
                .offer(&client, &reg, object.clone(), source.clone())
                .ok()?;
            binding.keep_grant(grant);
            Some(binding)
        }
    });

    let (dispatch, inbox_rx) = test_dispatch(79);
    let caller = test_caller();
    let disc: serde_json::Value = serde_json::from_str(
        &desktop
            .state
            .call_actions(
                &caller,
                Some(&dispatch),
                "discover",
                r#"{"v":1,"object":"obj-1"}"#,
            )
            .unwrap(),
    )
    .unwrap();
    let offer = disc["value"]["offers"][0]["offer"].as_str().unwrap();

    let inv: serde_json::Value = serde_json::from_str(
        &desktop
            .state
            .call_actions(
                &caller,
                Some(&dispatch),
                "invoke",
                &format!(r#"{{"v":1,"request":"req-abandon","offer":"{offer}","object":"obj-1"}}"#),
            )
            .unwrap(),
    )
    .unwrap();
    let op = inv["value"]["op"].as_str().unwrap();
    let reporter = rep_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(reporter.running());

    let watched: serde_json::Value = serde_json::from_str(
        &desktop
            .state
            .call_actions(
                &caller,
                Some(&dispatch),
                "watch",
                &format!(r#"{{"v":1,"op":"{op}","after":"2"}}"#),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(watched["ok"], true);
    let sub = watched["value"]["subscription"].as_str().unwrap();

    // Drop the last reporter -> Operation transitions to Unknown & ends reporting.
    // Give the watcher thread time to receive Unavailable and exit BEFORE we read inbox.
    drop(reporter);
    let msg = inbox_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    thread::sleep(Duration::from_millis(50));

    // The queued Unknown notification MUST still pass the inbox epoch/tag check.
    assert!(
        !crate::capability::stale_desktop_event(&msg, dispatch.epoch),
        "queued Unknown desktop_event was invalidated after watcher exited"
    );
    let json = crate::to_json(&msg.data);
    assert_eq!(json["desktop_event"]["subscription"], sub);
    assert_eq!(json["desktop_event"]["op"], op);
    assert_eq!(json["desktop_event"]["state"], "unknown");

    // Once the inbox consumes and drops the message, the watch retires cleanly.
    drop(msg);
    let unwatch: serde_json::Value = serde_json::from_str(
        &desktop
            .state
            .call_actions(
                &caller,
                Some(&dispatch),
                "unwatch",
                &format!(r#"{{"v":1,"subscription":"{sub}"}}"#),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(unwatch["ok"], true);
    assert_eq!(unwatch["value"]["closed"], false);
}
