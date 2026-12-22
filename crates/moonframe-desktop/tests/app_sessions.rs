//! Real runtime leases, independent files, and a recording window adapter.
#![allow(clippy::unwrap_used)]

use {
    moonframe_desktop::*,
    std::{
        collections::BTreeMap,
        fs,
        path::Path,
        sync::{Arc, Mutex},
        time::Instant,
    },
};

const CHILD: AppIdentity = AppIdentity::TrustedChild;

struct Stop;

impl CommandHandler for Stop {
    fn start(&self, _: AdmittedInput, _: Reporter) -> Result<(), Error> {
        panic!("restore must never issue a command")
    }
}

fn handlers() -> BTreeMap<CommandId, Arc<dyn CommandHandler>> {
    let stop: Arc<dyn CommandHandler> = Arc::new(Stop);
    BTreeMap::from([(CommandSpec::play_wav().id, stop)])
}

fn start(runtime: &mut DesktopRuntime, name: &str) -> (AppId, InstanceId) {
    let app = AppId::new(name).unwrap();
    let descriptor = AppDescriptor {
        app: app.clone(),
        title: name.into(),
        commands: vec![CommandSpec::play_wav()],
    };
    runtime.install(CHILD, descriptor).unwrap();
    let instance = runtime.start(&app, handlers()).unwrap();
    (app, instance)
}

fn entry() -> EntryId {
    EntryId::new("main").unwrap()
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

fn display(id: &str, x: f32) -> SessionDisplay {
    SessionDisplay {
        id: ObjectId::new(id).unwrap(),
        bounds: rect(x, 0., 1000., 800.),
        work_area: rect(x, 20., 1000., 760.),
    }
}

fn native(desktop: Frame, screen: Frame) -> Frame {
    if cfg!(target_os = "macos") {
        Frame {
            x: desktop.x - screen.x,
            y: desktop.y - screen.y,
            ..desktop
        }
    } else {
        desktop
    }
}

fn saved(screen: &SessionDisplay, desktop: Frame) -> Placement {
    Placement {
        view: entry(),
        state: WindowState::Maximized,
        frame: native(desktop, screen.bounds),
        display: Some(screen.id.clone()),
        screen: Some(screen.bounds),
    }
}

fn session_file(dir: &Path, app: &AppId) -> SessionFile {
    let mut policy = SessionPolicy::new();
    policy.allow_provider(
        HostId::new("studio").unwrap(),
        ProviderId::new(app.as_str()).unwrap(),
    );
    policy
        .allow_view(
            ViewSchema::new("preview", 1)
                .unwrap()
                .anchors()
                .field("frame", FieldKind::Number),
        )
        .unwrap();
    SessionFile::new(dir.join(app.as_str()), policy)
}

fn checkpoint(app: &AppId) -> Checkpoint {
    let mut checkpoint = Checkpoint::new();
    let object = ObjectRef::wav("studio", app.as_str(), "r1").unwrap();
    checkpoint.views.push(ViewEntry {
        id: entry(),
        component: ComponentId::new("preview").unwrap(),
        version: 1,
        document: Some(entry()),
        anchors: vec![object.id.clone()],
        selected: Some(object.id.clone()),
        position: None,
        state: BTreeMap::from([("frame".into(), ViewValue::Number(99))]),
    });
    checkpoint.add_document(entry(), object);
    checkpoint.placements.push(saved(
        &display("removed", 1000.),
        rect(1040., 50., 700., 300.),
    ));
    checkpoint
}

#[derive(Default)]
struct Events {
    asked: Vec<bool>,
    views: Vec<Availability>,
    places: Vec<Placement>,
}

struct Host {
    app: AppId,
    events: Arc<Mutex<Events>>,
    answer: Result<ObjectRef, Error>,
}

impl RestoreHost for Host {
    fn provider(&mut self, provider: &ProviderEntry) -> Result<(), Error> {
        assert_eq!(provider.provider.as_str(), self.app.as_str());
        Ok(())
    }

    fn document(&mut self, document: &DocumentEntry, asked: bool) -> Result<ObjectRef, Error> {
        assert_eq!(document.object.provider.as_str(), self.app.as_str());
        self.events.lock().unwrap().asked.push(asked);
        if !asked {
            return Err(Error::Denied);
        }
        self.answer.clone()
    }

    fn view(
        &mut self,
        view: &ViewEntry,
        document: Option<(Availability, Option<&ObjectRef>)>,
    ) -> Result<(), Error> {
        let (status, current) = document.unwrap();
        assert_eq!(status.is_available(), current.is_some());
        assert_eq!(view.state.get("frame"), Some(&ViewValue::Number(99)));
        assert_eq!(view.selected.as_ref(), view.anchors.first());
        self.events.lock().unwrap().views.push(status);
        Ok(())
    }

    fn place(&mut self, placement: &Placement) -> Result<(), Error> {
        self.events.lock().unwrap().places.push(placement.clone());
        Ok(())
    }
}

fn bind(
    sessions: &mut AppSessions,
    runtime: &DesktopRuntime,
    dir: &Path,
    app: &AppId,
    instance: &InstanceId,
    answer: Result<ObjectRef, Error>,
) -> Arc<Mutex<Events>> {
    let events = Arc::default();
    sessions
        .bind(
            runtime,
            app.clone(),
            CHILD,
            instance.clone(),
            session_file(dir, app),
            Host {
                app: app.clone(),
                events: Arc::clone(&events),
                answer,
            },
        )
        .unwrap();
    events
}

#[test]
fn restart_isolated_ids_permission_and_placement_once() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    {
        let mut runtime = DesktopRuntime::new(AppPolicy::trusted_children());
        let mut sessions = AppSessions::default();
        for name in ["one", "two"] {
            let (app, instance) = start(&mut runtime, name);
            bind(
                &mut sessions,
                &runtime,
                dir,
                &app,
                &instance,
                Err(Error::Denied),
            );
            assert_eq!(sessions.save(&runtime, &app, 0, checkpoint(&app)), Ok(1));
            assert_eq!(
                sessions.save(&runtime, &app, 0, checkpoint(&app)),
                Err(Error::Conflict)
            );
            let bytes = fs::read(dir.join(name)).unwrap();
            let saved = migrate(&bytes).unwrap();
            assert_eq!(saved.revision(), 1);
            assert!(
                !String::from_utf8(bytes)
                    .unwrap()
                    .contains(instance.as_str())
            );
        }
    }
    let mut runtime = DesktopRuntime::new(AppPolicy::trusted_children());
    let mut sessions = AppSessions::default();
    let (one, a) = start(&mut runtime, "one");
    let (two, b) = start(&mut runtime, "two");
    let original = session_file(dir, &one).load().unwrap().unwrap();
    let shown = &original.documents[0];
    let mut changed = shown.object.clone();
    changed.revision = Revision::new("r2").unwrap();
    let first = bind(&mut sessions, &runtime, dir, &one, &a, Ok(changed.clone()));
    let second = bind(
        &mut sessions,
        &runtime,
        dir,
        &two,
        &b,
        Ok(shown.object.clone()),
    );
    let displays = [display("primary", 0.)];
    for _ in 0..2 {
        let results = sessions.restore(&runtime, &displays);
        assert_eq!(results[&one], Ok(1));
        assert_eq!(results[&two], Ok(1));
    }
    assert_eq!(
        sessions.session(&runtime, &one).unwrap().checkpoint(),
        &original
    );
    assert_eq!(sessions.authorize(&runtime, &two, shown), Err(Error::Stale));
    assert_eq!(
        sessions.authorize(&runtime, &one, shown),
        Ok(Availability::Changed)
    );
    assert_eq!(
        sessions.session(&runtime, &one).unwrap().document(&entry()),
        Some((Availability::Changed, Some(&changed)))
    );
    let other = sessions
        .session(&runtime, &two)
        .unwrap()
        .checkpoint()
        .documents[0]
        .clone();
    assert_eq!(second.lock().unwrap().asked, [false]);
    assert_eq!(
        sessions.authorize(&runtime, &two, &other),
        Ok(Availability::Denied)
    );
    assert_eq!(second.lock().unwrap().views, [
        Availability::Denied,
        Availability::Denied
    ]);
    let events = first.lock().unwrap();
    assert_eq!(events.asked, [false, true]);
    assert_eq!(events.views, [Availability::Denied, Availability::Changed]);
    assert_eq!(events.places, [saved(
        &displays[0],
        rect(300., 50., 700., 300.)
    )]);
    assert_eq!(session_file(dir, &one).load().unwrap().unwrap(), original);
}

#[test]
fn rejects_changed_identity_foreign_instance_and_duplicate_file() {
    let temp = tempfile::tempdir().unwrap();
    let mut runtime = DesktopRuntime::new(AppPolicy::trusted_children());
    let (one, a) = start(&mut runtime, "one");
    let (two, b) = start(&mut runtime, "two");
    let mut sessions = AppSessions::default();
    let mut pair = |app: &AppId, identity, instance| {
        sessions.bind(
            &runtime,
            app.clone(),
            identity,
            instance,
            session_file(temp.path(), &one),
            Host {
                app: app.clone(),
                events: Arc::default(),
                answer: Err(Error::Denied),
            },
        )
    };
    let package = AppIdentity::AuthenticatedPackage {
        package: "one".into(),
        digest: "0123456789abcdef".into(),
    };
    assert_eq!(pair(&one, package, a.clone()), Err(Error::Denied));
    assert_eq!(pair(&one, CHILD, b.clone()), Err(Error::Denied));
    assert_eq!(
        pair(&one, CHILD, InstanceId::random()),
        Err(Error::Unavailable)
    );
    pair(&one, CHILD, a.clone()).unwrap();
    assert_eq!(pair(&one, CHILD, a), Err(Error::Conflict));
    assert_eq!(pair(&two, CHILD, b), Err(Error::Conflict));
}

#[test]
fn offline_reloaded_and_damaged_owners_leave_peers_live() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut runtime = DesktopRuntime::new(AppPolicy::trusted_children());
    let mut sessions = AppSessions::default();
    let (one, a) = start(&mut runtime, "one");
    let (two, b) = start(&mut runtime, "two");
    let first = bind(&mut sessions, &runtime, dir, &one, &a, Err(Error::Denied));
    let second = bind(&mut sessions, &runtime, dir, &two, &b, Err(Error::Stale));
    fs::write(dir.join("one"), "broken").unwrap();
    let original = checkpoint(&two);
    let shown = &original.documents[0];
    session_file(dir, &two).save(0, original.clone()).unwrap();
    let results = sessions.restore(&runtime, &[]);
    assert_eq!(results[&one], Err(Error::Invalid));
    assert_eq!(results[&two], Ok(1));
    assert_eq!(
        sessions.authorize(&runtime, &two, shown),
        Ok(Availability::Missing)
    );
    assert!(second.lock().unwrap().places.is_empty());
    runtime.stop(&a).unwrap();
    let replacement = runtime.start(&one, handlers()).unwrap();
    assert_eq!(
        sessions.restore(&runtime, &[])[&one],
        Err(Error::Unavailable)
    );
    assert!(first.lock().unwrap().asked.is_empty());
    assert_eq!(fs::read(dir.join("one")).unwrap(), b"broken");
    assert_eq!(
        sessions.session(&runtime, &two).unwrap().view(&entry()),
        Some(Availability::Missing)
    );
    runtime.reload(&b, handlers()).unwrap();
    assert_eq!(sessions.authorize(&runtime, &two, shown), Err(Error::Stale));
    assert_eq!(
        sessions.save(&runtime, &two, 1, original.clone()),
        Err(Error::Stale)
    );
    assert_eq!(second.lock().unwrap().asked, [false, true]);
    sessions.unbind(&one);
    assert!(sessions.session(&runtime, &one).is_err());
    runtime.stop(&replacement).unwrap();
}

#[test]
fn saving_ends_restore_without_replaying_when_a_peer_joins() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut runtime = DesktopRuntime::new(AppPolicy::trusted_children());
    let mut sessions = AppSessions::default();
    let (app, instance) = start(&mut runtime, "one");
    let original = checkpoint(&app);
    let shown = &original.documents[0];
    session_file(dir, &app).save(0, original.clone()).unwrap();
    let events = bind(
        &mut sessions,
        &runtime,
        dir,
        &app,
        &instance,
        Err(Error::Denied),
    );
    let screens = [display("primary", 0.)];
    assert_eq!(sessions.restore(&runtime, &screens)[&app], Ok(1));
    let (peer, other) = start(&mut runtime, "two");
    assert_eq!(
        sessions.save(&runtime, &app, 1, checkpoint(&peer)),
        Err(Error::Denied)
    );
    assert!(sessions.session(&runtime, &app).is_ok());
    assert_eq!(sessions.save(&runtime, &app, 1, checkpoint(&app)), Ok(2));
    bind(
        &mut sessions,
        &runtime,
        dir,
        &peer,
        &other,
        Err(Error::Denied),
    );
    let results = sessions.restore(&runtime, &screens);
    assert_eq!(results[&app], Ok(2));
    assert_eq!(results[&peer], Ok(0));
    assert_eq!(sessions.authorize(&runtime, &app, shown), Err(Error::Stale));
    assert_eq!(events.lock().unwrap().asked, [false]);
    assert_eq!(events.lock().unwrap().places.len(), 1);
    sessions.unbind(&app);
    bind(
        &mut sessions,
        &runtime,
        dir,
        &app,
        &instance,
        Err(Error::Denied),
    );
    assert_eq!(sessions.restore(&runtime, &screens)[&app], Ok(2));
    assert_eq!(sessions.authorize(&runtime, &app, shown), Err(Error::Stale));
}

#[test]
fn fitted_frames_follow_display_then_overlap_then_primary() {
    let primary = display("primary", 0.);
    let left = display("left", -1000.);
    let screens = [primary.clone(), left.clone()];
    let old = display("left", 1000.);
    let mut place = saved(&old, rect(1040., 80., 400., 300.));
    assert_eq!(
        place.fit(&screens),
        Some(saved(&left, rect(-960., 80., 400., 300.)))
    );
    place = saved(&display("removed", -1000.), rect(-350., -40., 500., 300.));
    assert_eq!(
        place.fit(&screens),
        Some(saved(&left, rect(-500., 20., 500., 300.)))
    );
    place = saved(&old, rect(5000., 800., 1700., 2000.));
    place.display = None;
    assert_eq!(
        place.fit(&screens),
        Some(saved(&primary, primary.work_area))
    );
    assert_eq!(place.fit(&[]), None);
    let mut bad = primary.clone();
    bad.work_area.width = f32::NAN;
    assert_eq!(
        place.fit(&[bad, left.clone()]),
        Some(saved(&left, left.work_area))
    );
    place.frame.width = f32::INFINITY;
    assert_eq!(place.fit(&screens), None);
}

#[test]
#[ignore = "worker timing including both file loads, no GUI"]
fn two_app_restore_bench() {
    let temp = tempfile::tempdir().unwrap();
    let mut runtime = DesktopRuntime::new(AppPolicy::trusted_children());
    let one = start(&mut runtime, "one");
    let two = start(&mut runtime, "two");
    let displays = [display("primary", 0.), display("other", -1000.)];
    for (app, _) in [&one, &two] {
        session_file(temp.path(), app)
            .save(0, checkpoint(app))
            .unwrap();
    }
    let mut samples = Vec::new();
    for _ in 0..200 {
        let mut sessions = AppSessions::default();
        for (app, instance) in [&one, &two] {
            bind(
                &mut sessions,
                &runtime,
                temp.path(),
                app,
                instance,
                Err(Error::Denied),
            );
        }
        let start = Instant::now();
        let results = sessions.restore(&runtime, &displays);
        samples.push(start.elapsed());
        assert!(results.values().all(Result::is_ok));
    }
    samples.sort_unstable();
    let at = |p: usize| samples[(samples.len() - 1) * p / 100];
    println!(
        "two apps load + restore + place: p50 {:?} p95 {:?} p99 {:?}",
        at(50),
        at(95),
        at(99)
    );
}
