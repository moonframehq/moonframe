//! Headless worker fixtures. No polling, sleeps, files or audio device.
#![allow(clippy::unwrap_used)]
use {
    super::*,
    std::{
        io::{ErrorKind, Read},
        sync::{
            Arc, Barrier, Mutex,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    },
};

#[derive(Default)]
struct Receiver(Mutex<Vec<(AdmittedInput, Reporter)>>);
impl CommandHandler for Receiver {
    fn start(&self, input: AdmittedInput, operation: Reporter) -> Result<(), Error> {
        lock(&self.0).push((input, operation));
        Ok(())
    }
}

impl Receiver {
    fn take(&self) -> (AdmittedInput, Reporter) {
        lock(&self.0).pop().unwrap()
    }
}

struct Fixture {
    clock: Arc<Mutex<Instant>>,
    registry: Registry,
    client: Client,
    receiver: Arc<Receiver>,
    registration: Registration,
    call: Invocation,
    grant: Grant,
}

impl Fixture {
    fn new() -> Self {
        let clock = Arc::new(Mutex::new(Instant::now()));
        let now = clock.clone();
        let registry = Registry::with_clock(Arc::new(move || *lock(&now)));
        let client = registry.client();
        let receiver = Arc::new(Receiver::default());
        let registration = registry
            .register("player", CommandSpec::play_wav(), receiver.clone())
            .unwrap();
        let object = ObjectRef::wav("cabinet", "fs", "1").unwrap();
        let source = BytesSource::wav("Pacific.wav", vec![4, 5, 6]).unwrap();
        let grant = registry
            .offer(&client, &registration, object.clone(), Arc::new(source))
            .unwrap();
        let call = Invocation {
            request: RequestId::random(),
            target: registration.target(),
            object: Some(object),
        };
        Self {
            clock,
            registry,
            client,
            receiver,
            registration,
            call,
            grant,
        }
    }

    fn invoke(&self) -> OperationId {
        self.client.invoke(self.call.clone()).unwrap()
    }
}

#[test]
fn closed_palette_discovery_and_invocation_stay_scoped() {
    let f = Fixture::new();
    let object = f.call.object.as_ref().unwrap();
    let foreign = f.registry.client();
    assert!(foreign.discover(object).unwrap().is_empty());
    assert_eq!(foreign.invoke(f.call.clone()), Err(Error::Denied));
    let mut changed = f.call.clone();
    changed.object.as_mut().unwrap().revision = Revision::new("2").unwrap();
    assert_eq!(f.client.invoke(changed.clone()), Err(Error::Denied));
    f.registration.set_enabled(false);
    let offers = f.client.discover(object).unwrap();
    assert_eq!(offers[0].target, f.call.target);
    assert!(!offers[0].enabled);
    assert_eq!(f.client.invoke(f.call.clone()), Err(Error::Disabled));
    f.registration.set_enabled(true);
    let id = f.invoke();
    assert_eq!(foreign.status(id), Err(Error::Denied));
    assert_eq!(foreign.cancel(id), Err(Error::Denied));
    assert!(matches!(foreign.watch(id, 0), Err(Error::Denied)));
    assert_eq!(f.client.invoke(changed), Err(Error::Conflict));
    let mut repeat = f.call.clone();
    repeat.request = RequestId::random();
    assert_eq!(f.client.invoke(repeat), Err(Error::Denied));
    assert!(f.client.discover(object).unwrap().is_empty());
    let (input, _owner) = f.receiver.take();
    let mut bytes = Vec::new();
    input.open().unwrap().read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, [4, 5, 6]);
}

#[test]
fn empty_discovery_is_scoped_separately_from_object_grants() {
    let f = Fixture::new();
    let mut spec = CommandSpec::play_wav();
    spec.input = InputSpec::None;
    let empty = f
        .registry
        .register("empty", spec, f.receiver.clone())
        .unwrap();
    let client: &dyn DesktopClient = &f.client;
    assert!(client.discover_empty().unwrap().is_empty());
    let grant = f.registry.offer_empty(&f.client, &empty).unwrap();
    assert!(f.registry.client().discover_empty().unwrap().is_empty());
    let offers = client.discover(f.call.object.as_ref().unwrap()).unwrap();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].target, f.registration.target());
    empty.set_enabled(false);
    let offers = client.discover_empty().unwrap();
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].target, empty.target());
    assert!(!offers[0].enabled);
    drop(grant);
    assert!(client.discover_empty().unwrap().is_empty());

    let _grant = f.registry.offer_empty(&f.client, &empty).unwrap();
    empty.set_enabled(true);
    let offer = client.discover_empty().unwrap().remove(0);
    assert!(offer.enabled);
    client
        .invoke(Invocation {
            target: offer.target,
            request: RequestId::random(),
            object: None,
        })
        .unwrap();
    assert!(f.receiver.take().0.object().is_none());
    assert!(client.discover_empty().unwrap().is_empty());
}

#[test]
fn duplicate_delivery_reserves_one_execution() {
    let f = Fixture::new();
    let barrier = Barrier::new(8);
    thread::scope(|scope| {
        let deliveries: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    f.invoke()
                })
            })
            .collect();
        let id = f.invoke();
        for delivery in deliveries {
            assert_eq!(delivery.join().unwrap(), id);
        }
    });
    assert_eq!(lock(&f.receiver.0).len(), 1);
}

#[test]
fn receiver_restart_invalidates_old_targets_even_if_titles_match() {
    let f = Fixture::new();
    assert!(matches!(
        f.registry
            .register("player", CommandSpec::play_wav(), f.receiver.clone()),
        Err(Error::Conflict)
    ));
    let id = f.invoke();
    let (input, reporter) = f.receiver.take();
    drop(f.registration);
    let new = f
        .registry
        .register("player", CommandSpec::play_wav(), f.receiver)
        .unwrap();
    assert_ne!(new.target(), f.call.target);
    assert_eq!(f.client.status(id).unwrap().state, State::Unknown);
    assert_eq!(f.client.invoke(f.call.clone()), Ok(id));
    let mut replay = f.call;
    replay.request = RequestId::random();
    assert_eq!(f.client.invoke(replay), Err(Error::Stale));
    assert!(matches!(input.open(), Err(Error::Denied)));
    assert!(reporter.fail(Error::DeviceFailed));
    assert_eq!(f.client.status(id).unwrap().code, Some(Error::DeviceFailed));
}

// Bound the wait in case a regression loses the final notification.
fn wait_for_update(mut watch: Subscription) -> mpsc::Receiver<Result<Snapshot, Error>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(watch.recv());
    });
    rx
}

#[test]
fn both_existing_and_resumed_watchers_can_reconcile_unknown() {
    let f = Fixture::new();
    let id = f.invoke();
    let (_, owner) = f.receiver.take();
    assert!(owner.running());
    let mut watch = f.client.watch(id, 0).unwrap();
    assert_eq!(watch.recv().unwrap().state, State::Running);
    drop(f.registration);
    let unknown = watch.recv().unwrap();
    assert_eq!(unknown.state, State::Unknown);
    let mut resumed = f.client.watch(id, unknown.seq).unwrap();
    assert_eq!(watch.try_recv(), Ok(None));
    assert_eq!(resumed.try_recv(), Ok(None));
    let waiting = [wait_for_update(watch), wait_for_update(resumed)];
    assert!(owner.complete());
    let completed = f.client.status(id).unwrap();
    assert_eq!(completed.state, State::Completed);
    assert_eq!(completed.seq, unknown.seq + 1);
    for rx in waiting {
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Ok(completed.clone())
        );
    }
}

#[test]
fn last_reporter_closes_an_unknown_subscription_without_repeating_the_snapshot() {
    let f = Fixture::new();
    let id = f.invoke();
    let (_, owner) = f.receiver.take();
    let last = owner.clone();
    assert!(owner.unknown());
    drop(owner);
    let mut watch = f.client.watch(id, 0).unwrap();
    let unknown = watch.recv().unwrap();
    assert_eq!(unknown.state, State::Unknown);
    assert_eq!(watch.try_recv(), Ok(None));
    let waiting = wait_for_update(watch);
    drop(last);
    assert_eq!(
        waiting.recv_timeout(Duration::from_secs(5)).unwrap(),
        Err(Error::Unavailable)
    );
    assert_eq!(f.client.status(id).unwrap(), unknown);
    assert_eq!(
        f.client.watch(id, unknown.seq).unwrap().try_recv(),
        Err(Error::Unavailable)
    );
}

#[test]
fn unopened_input_and_retained_reader_do_not_keep_abandoned_operations_alive() {
    let f = Fixture::new();
    let id = f.invoke();
    let (input, owner) = f.receiver.take();
    drop(owner);
    assert_eq!(f.client.status(id).unwrap().state, State::Unknown);
    assert!(matches!(input.open(), Err(Error::Denied)));

    let f = Fixture::new();
    let id = f.invoke();
    let (input, owner) = f.receiver.take();
    let mut reader = input.open().unwrap();
    assert!(owner.running());
    let mut watch = f.client.watch(id, 0).unwrap();
    assert_eq!(watch.recv().unwrap().state, State::Running);
    drop(owner);
    assert_eq!(watch.try_recv().unwrap().unwrap().state, State::Unknown);
    assert_eq!(
        reader.read(&mut [0]).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(watch.try_recv(), Err(Error::Unavailable));
}

#[test]
fn expiry_revocation_and_cancel_block_delivery() {
    let f = Fixture::new();
    f.invoke();
    *lock(&f.clock) += Duration::from_secs(30);
    assert!(matches!(f.receiver.take().0.open(), Err(Error::Stale)));
    let f = Fixture::new();
    f.invoke();
    drop(f.grant);
    assert!(matches!(f.receiver.take().0.open(), Err(Error::Denied)));
    let f = Fixture::new();
    let id = f.invoke();
    let (input, reporter) = f.receiver.take();
    let mut reader = input.open().unwrap();
    assert_eq!(reader.read(&mut [0]).unwrap(), 1);
    assert_eq!(f.client.cancel(id).unwrap().state, State::Accepted);
    assert!(reporter.cancel_requested());
    assert_eq!(
        reader.read(&mut [0]).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert!(reporter.cancelled());
    assert!(!reporter.running());
    assert_eq!(f.client.status(id).unwrap().state, State::Cancelled);
}

#[test]
fn subscriptions_coalesce_and_preserve_first_terminal_result() {
    let f = Fixture::new();
    let id = f.invoke();
    let mut watch = f.client.watch(id, 0).unwrap();
    let first = watch.recv().unwrap();
    assert_eq!(first.state, State::Accepted);
    assert_eq!(watch.try_recv().unwrap(), None);
    let (_, owner) = f.receiver.take();
    assert!(!owner.complete());
    assert!(owner.running());
    assert!(owner.progress(120));
    assert!(owner.progress(130));
    let latest = watch.recv().unwrap();
    assert_eq!(latest.progress, Some(130));
    assert_eq!(latest.seq, first.seq + 3);
    drop(watch);
    assert!(!owner.cancel_requested());
    let mut watch = f.client.watch(id, latest.seq).unwrap();
    assert!(owner.complete());
    assert!(!owner.progress(140));
    assert!(!owner.fail(Error::DeviceFailed));
    assert!(!owner.unknown());
    assert_eq!(watch.recv().unwrap().state, State::Completed);
    assert_eq!(watch.recv(), Err(Error::Unavailable));
    assert_eq!(f.client.cancel(id).unwrap().state, State::Completed);
    assert!(!owner.cancel_requested());
}

#[test]
fn disconnect_detaches_watchers_without_cancelling_playback() {
    let f = Fixture::new();
    let id = f.invoke();
    let (_, reporter) = f.receiver.take();
    assert!(reporter.running());
    let mut watch = f.client.watch(id, 2).unwrap();
    drop(f.client);
    assert_eq!(watch.recv(), Err(Error::Unavailable));
    assert!(!reporter.cancel_requested());
    assert!(reporter.complete());
}

#[test]
fn scope_and_epoch_limits_apply_even_without_an_object() {
    struct Finish(AtomicUsize);
    impl CommandHandler for Finish {
        fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
            assert!(input.object().is_none());
            self.0.fetch_add(1, Ordering::Relaxed);
            reporter.running();
            reporter.complete();
            Ok(())
        }
    }
    let registry = Registry::new();
    let client = registry.client();
    let receiver = Arc::new(Finish(AtomicUsize::new(0)));
    let mut spec = CommandSpec::play_wav();
    spec.scope = Scope::Document;
    spec.input = InputSpec::None;
    assert!(matches!(
        registry.register("player", spec.clone(), receiver.clone()),
        Err(Error::Invalid)
    ));
    let registration = registry
        .register_document("player", ObjectId::random(), spec, receiver.clone())
        .unwrap();
    let new_call = || Invocation {
        request: RequestId::random(),
        target: registration.target(),
        object: None,
    };
    assert_eq!(client.invoke(new_call()), Err(Error::Denied));
    for _ in 0..1024 {
        let _grant = registry.offer_empty(&client, &registration).unwrap();
        let call = new_call();
        let first = client.invoke(call.clone()).unwrap();
        assert_eq!(client.invoke(call), Ok(first));
    }
    let _grant = registry.offer_empty(&client, &registration).unwrap();
    assert_eq!(client.invoke(new_call()), Err(Error::Busy));
    assert_eq!(receiver.0.load(Ordering::Relaxed), 1024);
}

#[test]
fn wire_ids_are_bounded_and_counters_are_exact_decimal_strings() {
    let f = Fixture::new();
    let mut call = f.call;
    call.target.generation = u64::MAX;
    let mut value = serde_json::to_value(&call).unwrap();
    assert_eq!(value["target"]["generation"], u64::MAX.to_string());
    assert_eq!(
        serde_json::from_value::<Invocation>(value.clone()).unwrap(),
        call
    );
    for bad in ["", "/tmp/file", &"x".repeat(129)] {
        value["request"] = bad.into();
        assert!(serde_json::from_value::<Invocation>(value.clone()).is_err());
    }
    value["request"] = "req1".into();
    value["principal"] = "somebody".into();
    assert!(serde_json::from_value::<Invocation>(value).is_err());
}

#[test]
fn watch_canceller_wakes_only_its_subscription_without_cancelling_operation() {
    let f = Fixture::new();
    let id = f.client.invoke(f.call).unwrap();
    let (_, reporter) = f.receiver.take();
    assert!(reporter.running());
    let mut first = f.client.watch(id, 2).unwrap();
    let mut second = f.client.watch(id, 2).unwrap();
    let canceller = first.canceller();
    let waiter = thread::spawn(move || first.recv());
    thread::sleep(Duration::from_millis(15));
    canceller.cancel();
    assert_eq!(waiter.join().unwrap(), Err(Error::Unavailable));
    assert!(!reporter.cancel_requested());
    assert!(reporter.complete());
    assert_eq!(second.recv().unwrap().state, State::Completed);
}
