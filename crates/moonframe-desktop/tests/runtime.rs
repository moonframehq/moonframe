#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::*,
    std::{
        collections::BTreeMap,
        fs,
        io::Read,
        path::Path,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Instant,
    },
};

const CHILD: AppIdentity = AppIdentity::TrustedChild;

fn manifest(name: &str) -> AppDescriptor {
    AppDescriptor {
        app: AppId::new(name).unwrap(),
        title: name.into(),
        commands: vec![CommandSpec::play_wav()],
    }
}

fn play() -> CommandId {
    CommandSpec::play_wav().id
}

fn runtime() -> DesktopRuntime {
    DesktopRuntime::new(AppPolicy::trusted_children().allow_command(play()))
}

#[derive(Default)]
struct Sink(AtomicUsize);

impl CommandHandler for Sink {
    fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
        let mut bytes = Vec::new();
        input
            .open()?
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Denied)?;
        assert_eq!(bytes, b"selected");
        self.0.fetch_add(1, Ordering::Relaxed);
        reporter.running();
        reporter.complete();
        Ok(())
    }
}

fn handlers(sink: Arc<dyn CommandHandler>) -> BTreeMap<CommandId, Arc<dyn CommandHandler>> {
    BTreeMap::from([(play(), sink)])
}

fn launch(rt: &mut DesktopRuntime, name: &str) -> (InstanceId, Arc<Sink>) {
    let app = manifest(name);
    rt.install(CHILD, app.clone()).unwrap();
    let sink = Arc::new(Sink::default());
    let id = rt.start(&app.app, handlers(sink.clone())).unwrap();
    (id, sink)
}

#[derive(Default)]
struct Owner {
    error: Option<Error>,
    resolves: AtomicUsize,
}

impl ShelfOwner for Owner {
    fn resolve(&self, object: &ObjectRef) -> Result<Resolution, Error> {
        self.resolves.fetch_add(1, Ordering::Relaxed);
        if let Some(err) = self.error {
            return Err(err);
        }
        Ok(Resolution::Ready(self.relink(object, None)?))
    }

    fn relink(
        &self,
        object: &ObjectRef,
        hint: Option<&ObjectRef>,
    ) -> Result<ResolvedObject, Error> {
        Ok(ResolvedObject {
            object: hint.unwrap_or(object).clone(),
            description: Description::wav("Clip"),
            source: Arc::new(BytesSource::wav("Clip", b"selected".to_vec())?),
        })
    }
}

fn stage(rt: &mut DesktopRuntime, owner: Arc<Owner>) -> ShelfItem {
    let object = ObjectRef::wav("cabinet", "files", "1").unwrap();
    rt.register_owner(object.origin.clone(), object.provider.clone(), owner)
        .unwrap();
    rt.shelf()
        .stage(object, Description::wav("Clip"), None)
        .unwrap()
}

fn single(rt: &DesktopRuntime, item: &ShelfItem) -> AppCandidate {
    let Choice::Single(candidate) = rt.choose(&item.id, &play()).unwrap() else {
        panic!("expected one live receiver");
    };
    candidate
}

fn call(item: &ShelfItem, candidate: &AppCandidate) -> Invocation {
    Invocation {
        request: RequestId::random(),
        target: candidate.offer.target.clone(),
        object: Some(item.object.clone()),
    }
}

#[test]
fn two_receivers_one_approved_action_no_ambient_grant() {
    let mut rt = runtime();
    let owner = Arc::new(Owner::default());
    let item = stage(&mut rt, owner.clone());
    let (_, a) = launch(&mut rt, "a");
    let (_, b) = launch(&mut rt, "b");
    let client = rt.registry().client();
    let Choice::Ambiguous(candidates) = rt.choose(&item.id, &play()).unwrap() else {
        panic!("must ask");
    };
    let [first, second] = candidates.as_slice() else {
        panic!("unexpected candidates")
    };
    assert_eq!(owner.resolves.load(Ordering::Relaxed), 0);
    assert!(client.discover(&item.object).unwrap().is_empty());
    assert_eq!(client.invoke(call(&item, second)), Err(Error::Denied));
    let mut spoof = first.clone();
    spoof.offer.target = second.offer.target.clone();
    assert!(matches!(
        rt.offer(&client, &item.id, &spoof),
        Err(Error::Stale)
    ));
    let foreign = runtime().registry().client();
    assert!(matches!(
        rt.offer_checked(&foreign, &item, second),
        Err(Error::Denied)
    ));
    assert_eq!(owner.resolves.load(Ordering::Relaxed), 0);
    let _grant = rt.offer_checked(&client, &item, second).unwrap();
    assert_eq!(
        client.discover(&item.object).unwrap(),
        std::slice::from_ref(&second.offer)
    );
    assert_eq!(
        rt.registry().client().invoke(call(&item, second)),
        Err(Error::Denied)
    );
    assert_eq!(client.invoke(call(&item, first)), Err(Error::Denied));
    let request = call(&item, second);
    let id = client.invoke(request.clone()).unwrap();
    assert_eq!(client.status(id).unwrap().state, State::Completed);
    assert_eq!(client.invoke(request), Ok(id));
    assert_eq!(client.invoke(call(&item, second)), Err(Error::Denied));
    assert_eq!(a.0.load(Ordering::Relaxed), 0);
    assert_eq!(b.0.load(Ordering::Relaxed), 1);
}

#[test]
fn configured_roots_ignore_neighbors_and_fail_closed_on_replacement() {
    let mut rt = runtime();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("player");
    fs::create_dir(&root).unwrap();
    let app = manifest("player");
    let path = root.join("desktop.json");
    let trusted = serde_json::to_vec(&app).unwrap();
    fs::write(&path, &trusted).unwrap();
    let rogue = manifest("imposter");
    fs::write(
        folder.path().join("desktop.json"),
        serde_json::to_vec(&rogue).unwrap(),
    )
    .unwrap();
    let untrusted = AppIdentity::AuthenticatedPackage {
        package: "player".into(),
        digest: "unverified-package".into(),
    };
    assert_eq!(rt.install_root(untrusted, &root, &app), Err(Error::Denied));
    assert_eq!(
        rt.install_root(CHILD, Path::new("player"), &app),
        Err(Error::Invalid)
    );
    assert_eq!(
        rt.install_root(CHILD, folder.path(), &app),
        Err(Error::Denied)
    );
    rt.install_root(CHILD, &root, &app).unwrap();
    assert_eq!(rt.installed(), std::slice::from_ref(&app));
    assert_eq!(rt.start(&rogue.app, BTreeMap::new()), Err(Error::Denied));
    assert_eq!(rt.install(CHILD, app.clone()), Err(Error::Conflict));
    let item = stage(&mut rt, Arc::default());
    assert_eq!(rt.choose(&item.id, &play()), Ok(Choice::None));
    let sink = Arc::new(Sink::default());
    fs::write(&path, vec![b' '; 65537]).unwrap();
    assert_eq!(
        rt.start(&app.app, handlers(sink.clone())),
        Err(Error::TooLarge)
    );
    fs::write(&path, trusted).unwrap();
    let instance = rt.start(&app.app, handlers(sink.clone())).unwrap();
    let client = rt.registry().client();
    let chosen = single(&rt, &item);
    let _grant = rt.offer(&client, &item.id, &chosen).unwrap();
    let mut hostile = serde_json::to_value(app).unwrap();
    hostile["exec"] = "/tmp/hostile".into();
    fs::write(&path, hostile.to_string()).unwrap();
    assert_eq!(rt.reload(&instance, handlers(sink)), Err(Error::Invalid));
    assert_eq!(client.invoke(call(&item, &chosen)), Err(Error::Stale));
    assert_eq!(rt.choose(&item.id, &play()), Ok(Choice::None));
}

#[cfg(unix)]
#[test]
fn no_link_traversal_in_root_or_manifest() {
    use std::os::unix::fs::symlink;
    let mut rt = runtime();
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("app");
    fs::create_dir(&root).unwrap();
    let app = manifest("player");
    let path = root.join("desktop.json");
    fs::write(&path, serde_json::to_vec(&app).unwrap()).unwrap();
    let link = folder.path().join("alias");
    symlink(&root, &link).unwrap();
    assert_eq!(rt.install_root(CHILD, &link, &app), Err(Error::Denied));
    symlink(&path, folder.path().join("desktop.json")).unwrap();
    assert_eq!(
        rt.install_root(CHILD, folder.path(), &app),
        Err(Error::Denied)
    );
    assert!(rt.installed().is_empty());
}

#[test]
fn denied_and_missing_sources_never_grant() {
    for error in [Error::Denied, Error::Unavailable, Error::Stale] {
        let mut rt = runtime();
        launch(&mut rt, "player");
        let item = stage(
            &mut rt,
            Arc::new(Owner {
                error: Some(error),
                ..Owner::default()
            }),
        );
        let client = rt.registry().client();
        let chosen = single(&rt, &item);
        assert_eq!(rt.offer(&client, &item.id, &chosen).err(), Some(error));
        assert!(client.discover(&item.object).unwrap().is_empty());
    }
}

#[test]
fn relink_and_owner_reconnect_do_not_redirect_permission() {
    let mut rt = runtime();
    let (_, sink) = launch(&mut rt, "player");
    let item = stage(&mut rt, Arc::default());
    let client = rt.registry().client();
    let chosen = single(&rt, &item);
    let replacement = ObjectRef::wav("cabinet", "files", "2").unwrap();
    let fresh = rt
        .shelf()
        .relink(&item.id, Some(replacement), None)
        .unwrap();
    assert!(matches!(
        rt.offer_checked(&client, &item, &chosen),
        Err(Error::Stale)
    ));
    let _grant = rt.offer_checked(&client, &fresh, &chosen).unwrap();
    let object = &fresh.object;
    rt.unregister_owner(&object.origin, &object.provider)
        .unwrap();
    assert_eq!(rt.choose(&item.id, &play()), Err(Error::Unavailable));
    rt.register_owner(
        object.origin.clone(),
        object.provider.clone(),
        Arc::new(Owner::default()),
    )
    .unwrap();
    let op = client.invoke(call(&fresh, &chosen)).unwrap();
    assert_eq!(client.status(op).unwrap().code, Some(Error::Stale));
    assert_eq!(sink.0.load(Ordering::Relaxed), 0);
}

#[test]
fn reload_exit_restart_and_shutdown_retire_old_grants() {
    let mut rt = runtime();
    let (instance, sink) = launch(&mut rt, "player");
    let item = stage(&mut rt, Arc::default());
    let client = rt.registry().client();
    let first = single(&rt, &item);
    let _first = rt.offer(&client, &item.id, &first).unwrap();
    assert_eq!(rt.reload(&instance, BTreeMap::new()), Err(Error::Invalid));
    assert_eq!(single(&rt, &item), first);
    rt.reload(&instance, handlers(sink.clone())).unwrap();
    assert_eq!(client.invoke(call(&item, &first)), Err(Error::Stale));
    assert!(matches!(
        rt.offer(&client, &item.id, &first),
        Err(Error::Stale)
    ));
    let second = single(&rt, &item);
    assert_ne!(first.offer.target, second.offer.target);
    let _second = rt.offer(&client, &item.id, &second).unwrap();
    rt.stop(&instance).unwrap();
    assert_eq!(client.invoke(call(&item, &second)), Err(Error::Stale));
    let next = rt.start(&first.app, handlers(sink.clone())).unwrap();
    assert_ne!(instance, next);
    assert_eq!(rt.stop(&instance), Err(Error::Stale));
    let last = single(&rt, &item);
    let _last = rt.offer(&client, &item.id, &last).unwrap();
    let directory = rt.directory().clone();
    let shelf = rt.shelf().clone();
    rt.shutdown();
    rt.shutdown();
    assert_eq!(client.invoke(call(&item, &last)), Err(Error::Stale));
    assert!(client.discover(&item.object).unwrap().is_empty());
    assert_eq!(
        directory.choose(&Kind::audio(), "audio/wav", &play()),
        Ok(Choice::None)
    );
    assert_eq!(shelf.get(&item.id).unwrap().state, ShelfState::Offline);
    assert_eq!(rt.install(CHILD, manifest("new")), Err(Error::Unavailable));
    assert_eq!(sink.0.load(Ordering::Relaxed), 0);
}

#[test]
#[ignore = "release worker timings against direct shelf/directory calls"]
fn measure_runtime() {
    let mut rt = runtime();
    let item = stage(&mut rt, Arc::default());
    for i in 0..8 {
        launch(&mut rt, &format!("player-{i}"));
    }
    let command = play();
    for runtime in [false, true] {
        let mut discovery = Vec::with_capacity(2000);
        let mut transfer = Vec::with_capacity(2000);
        for _ in 0..2000 {
            let client = rt.registry().client();
            let start = Instant::now();
            let choice = if runtime {
                rt.choose(&item.id, &command).unwrap()
            } else {
                let row = rt.shelf().get(&item.id).unwrap();
                rt.directory()
                    .choose_any(&row.object.kind, &row.representations, &command)
                    .unwrap()
            };
            let Choice::Ambiguous(players) = choice else {
                panic!("missing players")
            };
            discovery.push(start.elapsed());
            let chosen = &players[0];
            let start = Instant::now();
            let _grant = if runtime {
                rt.offer_checked(&client, &item, chosen).unwrap()
            } else {
                let resolved = rt.shelf().resolve(&item.id).unwrap();
                rt.directory()
                    .offer_to(
                        &client,
                        &chosen.offer.target,
                        resolved.object,
                        resolved.source,
                    )
                    .unwrap()
            };
            let op = client.invoke(call(&item, chosen)).unwrap();
            assert_eq!(client.status(op).unwrap().state, State::Completed);
            transfer.push(start.elapsed());
        }
        for (label, mut samples) in [("choose", discovery), ("transfer", transfer)] {
            samples.sort_unstable();
            println!(
                "runtime={runtime} {label} p50 {:?} p95 {:?} p99 {:?}",
                samples[1000], samples[1900], samples[1980]
            );
        }
    }
}

#[test]
fn exit_revokes_even_while_adapter_is_describing() {
    use std::{sync::Barrier, thread};
    struct Paused(Arc<Barrier>);
    impl ObjectSource for Paused {
        fn describe(&self, _: &DescribePermit) -> Result<Description, Error> {
            self.0.wait();
            self.0.wait();
            Ok(Description::wav("Clip"))
        }

        fn open(&self, _: ReadOnce) -> Result<BoundedReader, Error> {
            unreachable!()
        }
    }

    let mut rt = runtime();
    let (instance, _) = launch(&mut rt, "player");
    let item = stage(&mut rt, Arc::default());
    let client = rt.registry().client();
    let chosen = single(&rt, &item);
    let _grant = rt.offer(&client, &item.id, &chosen).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let source = Arc::new(Paused(barrier.clone()));
    let directory = rt.directory().clone();
    let target = chosen.offer.target.clone();
    let object = item.object.clone();
    let worker = thread::spawn(move || {
        directory.offer_to(&directory.registry().client(), &target, object, source)
    });
    barrier.wait();
    rt.stop(&instance).unwrap();
    let old = client.discover(&item.object).unwrap();
    barrier.wait();
    let result = worker.join().unwrap();
    assert!(old.is_empty());
    assert_eq!(result.err(), Some(Error::Stale));
}

#[test]
fn reload_interrupts_open_reader_and_drop_retires_replacement() {
    use std::sync::mpsc::{Sender, channel};

    struct Streaming(Sender<(BoundedReader, Reporter)>);

    impl CommandHandler for Streaming {
        fn start(&self, input: AdmittedInput, reporter: Reporter) -> Result<(), Error> {
            let reader = input.open()?;
            reporter.running();
            self.0
                .send((reader, reporter))
                .map_err(|_| Error::Unavailable)
        }
    }

    let mut rt = runtime();
    let item = stage(&mut rt, Arc::default());
    let app = manifest("stream");
    rt.install(CHILD, app.clone()).unwrap();
    let (send, receive) = channel();
    let instance = rt
        .start(&app.app, handlers(Arc::new(Streaming(send))))
        .unwrap();
    let client = rt.registry().client();
    let chosen = single(&rt, &item);
    let _grant = rt.offer_checked(&client, &item, &chosen).unwrap();
    let op = client.invoke(call(&item, &chosen)).unwrap();
    let (mut reader, _reporter) = receive.try_recv().unwrap();
    let mut byte = [0];
    reader.read_exact(&mut byte).unwrap();
    assert_eq!(client.status(op).unwrap().state, State::Running);
    rt.reload(&instance, handlers(Arc::new(Sink::default())))
        .unwrap();
    assert_eq!(client.status(op).unwrap().state, State::Unknown);
    assert_eq!(
        reader.read(&mut byte).unwrap_err().kind(),
        std::io::ErrorKind::PermissionDenied
    );
    let replacement = single(&rt, &item);
    let _fresh = rt.offer(&client, &item.id, &replacement).unwrap();
    drop(rt);
    assert_eq!(client.invoke(call(&item, &replacement)), Err(Error::Stale));
}
