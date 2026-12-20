//! In-session replacement through real Luau controls and runtime grants.
use {
    super::*,
    PointerPhase::Down,
    moonframe_desktop::{
        AppId, Choice, CommandId, DesktopClient, DesktopRuntime, ExportRegistry, Invocation,
        RequestId, Shortcut, State,
    },
};

fn runtime(scene: &Scene) -> &DesktopRuntime {
    scene.desk.tray.as_ref().unwrap().runtime()
}

fn connect() -> Shortcut {
    Shortcut {
        app: AppId::new("studio").unwrap(),
        command: CommandId::new("studio.connect-recorder").unwrap(),
        document: None,
    }
}

#[test]
fn launcher_replaces_only_studio_and_rejects_callbacks_before_and_after_reconnect() {
    let mut scene = Scene::open();
    let (advance, stops) = sound::tests::tracked_output(&mut scene.desk.sound);
    scene.key("6");
    scene.edit("log", "Keep the wind");
    let old_log = scene.input("log");
    let old_pin = scene.pointer(|_, m| m.get("action") == Some(&"pin".into()));
    let old_stage = scene.pointer(|_, m| m.get("action") == Some(&"stage".into()));
    let old_seek = scene.pointer(|_, m| m.get("seek") == Some(&true.into()));
    scene.click("track", int(3));
    scene.click("action", "pin".into());
    scene.key("3");
    scene.click("print", int(3));
    scene.click("zoom", true.into());
    let tab = scene.keyed("window-2");
    scene.press(&tab, Down, 0., 0.);
    scene.press(&tab, PointerPhase::Up, -90., 12.);
    scene.edit("press", "Keep this ink");
    let old_resume = scene.pointer(|_, m| m.get("op") == Some(&"resume".into()));
    scene.press(&old_resume, Down, 0., 0.);
    advance(1234);
    assert!(scene.desk.poll());
    scene.publish();
    let old_stop = scene.pointer(|_, m| m.get("op") == Some(&"stop".into()));
    let old_close = scene.pointer(|_, m| m.get("action") == Some(&"close".into()));
    let before = scene.desk.snapshot();
    scene.key("l");
    let restart = scene.pointer(|_, m| m.get("action") == Some(&"restart".into()));
    scene.press(&restart, Down, 0., 0.);
    assert_eq!(stops(), 1);
    let after = scene.desk.snapshot();
    assert_ne!(before.get("studio"), after.get("studio"));
    assert!(!scene.desk.studio().is_empty());
    assert_eq!(before.get("screens"), after.get("screens"));
    assert!(scene.input("press").focus);
    assert_eq!(scene.input("press").value.as_deref(), Some("Keep this ink"));
    let text = scene.app.drawn_text(&TextOf::Mod(SHELL.into())).unwrap();
    assert!(text.contains("Lagoon   /   LT–03") && text.contains("178%"));
    assert!(scene.desk.pinned && scene.desk.controls.is_none());
    assert!(!scene.desk.needs_tick());
    assert_eq!(
        scene.desk.sound.snapshot(),
        sound::Deck::default().snapshot()
    );
    for p in [&restart, &old_pin, &old_close, &old_stop] {
        scene.press(p, Down, 0., 0.);
    }
    assert_eq!(scene.desk.snapshot(), after);
    scene.click("action", "pin".into());
    assert!(!scene.desk.needs_tick());
    assert_ne!(
        scene.desk.snapshot().get("tool").unwrap().get("mount"),
        before.get("tool").unwrap().get("mount")
    );
    let _advance = sound::tests::fake_output(&mut scene.desk.sound);
    scene.press(&old_resume, Down, 0., 0.);
    assert!(!scene.desk.needs_tick());
    scene.click("op", "seek".into());
    scene.press(&old_stop, Down, 0., 0.);
    scene.press(&old_close, Down, 0., 0.);
    assert!(scene.desk.mounted_visible());
    scene.key("6");
    scene.send(
        None,
        Input::message_at(old_log.change.as_ref().unwrap(), "stale", 5),
    );
    assert_eq!(scene.input("log").value.as_deref(), Some("Keep the wind"));
    scene.press(&old_seek, Down, -30., 0.);
    scene.press(&old_stage, Down, 0., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(8000)));
    assert_eq!(scene.desk.menu, "");
    // Also deliver an already queued provider message, bypassing Luau's filter.
    assert!(!scene.desk.event(&Data::map([
        ("action", "sound".into()),
        ("studio", before.get("studio").unwrap().clone()),
        ("op", "stop".into()),
        ("id", int(4)),
    ])));
    assert_eq!(scene.desk.layout.focused(), Some(WindowId(6)));
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(8000)));
}

#[test]
fn keyboard_restart_retires_resolved_exports_grants_and_staged_objects() {
    let mut scene = Scene::open();
    scene.key("k");
    scene.click("track", int(2));
    scene.key("shift-s");
    let old_load = scene.pointer(|_, m| m.get("action") == Some(&"load".into()));
    let rt = runtime(&scene);
    let item = rt.shelf().list(None, 1).unwrap().items.remove(0);
    let resolved = rt.shelf().resolve(&item.id).unwrap();
    let export = || {
        ExportRegistry::standard().export_for_foreign(&resolved, "audio/wav", sound::END * 4 + 4096)
    };
    assert!(export().is_ok());
    let load = CommandId::new("artwork.load-recording").unwrap();
    let Choice::Single(art) = rt.choose(&item.id, &load).unwrap() else {
        panic!("missing Artwork")
    };
    let studio = rt.directory().resolve_shortcut(&connect()).unwrap();
    let client = rt.registry().client();
    let call = Invocation {
        request: RequestId::random(),
        target: art.offer.target.clone(),
        object: Some(item.object.clone()),
    };
    assert_eq!(client.invoke(call.clone()), Err(Error::Denied));
    let _load = rt.offer_checked(&client, &item, &art).unwrap();
    let _mount = rt
        .directory()
        .offer_empty_to(&client, &studio.offer.target)
        .unwrap();
    assert!(!client.discover(&item.object).unwrap().is_empty());
    assert!(!client.discover_empty().unwrap().is_empty());
    let screens = scene.desk.snapshot();
    scene.key("shift-r");
    assert_eq!(scene.desk.snapshot().get("screens"), screens.get("screens"));
    assert!(scene.desk.layout.dragging());
    assert!(export().is_err());
    assert!(runtime(&scene).shelf().resolve(&item.id).is_err());
    assert!(client.discover_empty().unwrap().is_empty());
    assert_eq!(
        client.invoke(Invocation {
            request: RequestId::random(),
            target: studio.offer.target,
            object: None
        }),
        Err(Error::Stale)
    );
    // Artwork is still running, but the checked source rejects redemption.
    let op = client.invoke(call).unwrap();
    assert_eq!(client.status(op).unwrap().state, State::Failed);
    assert!(runtime(&scene).offer_checked(&client, &item, &art).is_err());
    scene.click("track", int(2));
    scene.key("shift-s");
    let rt = runtime(&scene);
    let fresh = rt.shelf().list(None, 1).unwrap().items.remove(0);
    assert_ne!(fresh.object, item.object);
    let Choice::Single(same_art) = rt.choose(&fresh.id, &load).unwrap() else {
        panic!("lost Artwork")
    };
    assert_eq!(art, same_art);
    scene.click("track", int(3));
    scene.press(&old_load, Down, 0., 0.);
    assert_eq!(scene.desk.sound.track(), 2);
    assert!(!scene.desk.pinned);
    scene.click("action", "load".into());
    assert_eq!(scene.desk.sound.track(), 1);
    assert!(scene.desk.mounted_visible());
    assert!(!scene.desk.needs_tick());
}

#[test]
fn failed_registration_rolls_back_only_studio_and_allows_retry() {
    let (mut scene, _) = mounted_playback();
    scene.edit("press", "Before failure");
    scene.desk.disconnect_studio().unwrap();
    scene.publish();
    assert!(!scene.desk.needs_tick());
    // Occupy the provider name so the receiver starts but the shelf
    // registration fails. The half-started instance must be stopped.
    let blocker = scene.desk.tray.as_ref().unwrap().block_restart().unwrap();
    let (_, retry) = scene
        .input("press")
        .keys
        .into_iter()
        .find(|(key, _)| key.secondary && key.shift && key.key == "r")
        .unwrap();
    scene.send(None, retry);
    assert!(scene.desk.studio().is_empty());
    assert!(scene.desk.notice.contains("offline"));
    assert!(
        runtime(&scene)
            .directory()
            .resolve_shortcut(&connect())
            .is_err()
    );
    assert!(!scene.desk.needs_tick());
    assert!(scene.desk.pinned && scene.desk.controls.is_none());
    assert!(scene.input("press").focus);
    scene.edit("press", "Still editing");
    scene.click("print", int(4));
    scene.key("k");
    drop(blocker);
    scene.click("action", "restart".into());
    assert!(!scene.desk.studio().is_empty());
    assert!(scene.desk.pinned && scene.desk.controls.is_none());
    scene.click("action", "pin".into());
    assert!(scene.desk.mounted_visible());
    scene.key("3");
    assert_eq!(scene.input("press").value.as_deref(), Some("Still editing"));
    assert!(!scene.desk.needs_tick());
}

#[test]
#[ignore = "timing, run alone with --ignored --nocapture"]
fn restart_latency() {
    let mut scene = Scene::open();
    scene.key("k");
    let mut times = Vec::new();
    for i in 0..330 {
        scene.click("action", "pin".into());
        let start = Instant::now();
        scene.key("shift-r");
        if i >= 30 {
            times.push(start.elapsed());
        }
        assert!(!scene.desk.studio().is_empty());
        assert!(scene.desk.pinned && scene.desk.controls.is_none());
    }
    times.sort();
    println!(
        "300 restarts in split, p50 {:?} p95 {:?} p99 {:?} max {:?}, {} over 8.33 ms",
        times[150],
        times[285],
        times[297],
        times[299],
        times.iter().filter(|t| t.as_micros() > 8330).count()
    );
}
