//! The relay with a real engine: ignored by `cargo test`, as CI has no
//! FFmpeg; `just test-media` runs it on the engine it built.

use {
    super::*,
    moonframe_providers::Event,
    std::sync::{Arc, Mutex, mpsc},
};

/// The engine `just media-engine` built, if it did.
fn built() -> Option<std::path::PathBuf> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("engine/target/release")
        .join(crate::ENGINE);
    path.is_file().then_some(path)
}

#[test]
#[ignore = "needs the engine built (just media-engine)"]
fn the_relay_starts_the_engine_and_publishes_its_state() {
    let engine = built().expect("just media-engine first");
    // SAFETY: the only test that sets it, before the relay reads it.
    unsafe { std::env::set_var("MOONFRAME_MEDIA_ENGINE", &engine) };
    let (sender, events) = mpsc::channel();
    let sender = Arc::new(Mutex::new(sender));
    let host = Handle::new(
        "media",
        std::path::Path::new("."),
        from_json(&json!({ "askers": ["test"] })).unwrap(),
        Arc::new(move |event| {
            let _ = sender.lock().map(|sender| sender.send(event));
        }),
    );
    let mut relay = Relay::default();
    relay.start(&host).unwrap();
    assert!(relay.askers.allows("test"));
    let document = json!({ "fps": 25, "width": 64, "height": 36, "tracks": [] });
    relay.receive(
        &host,
        "test",
        from_json(&json!({ "open": document })).unwrap(),
    );
    relay.receive(
        &host,
        "test",
        from_json(&json!({ "peaks": { "path": "/nowhere" } })).unwrap(),
    );
    let (mut opened, mut replied) = (false, false);
    let until = Instant::now() + Duration::from_secs(30);
    while !(opened && replied) && Instant::now() < until {
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(Event::Published { data, .. }) => {
                let state = to_json(&data);
                assert_ne!(state["state"], json!("failed"), "{state}");
                opened |= state["open"] == json!(true) && state["ring"].as_str().is_some();
            },
            Ok(Event::Sent { to, msg, .. }) => {
                assert_eq!(to, "test");
                assert_eq!(to_json(&msg)["peaks"]["pending"], json!(true));
                replied = true;
            },
            _ => {},
        }
    }
    assert!(opened && replied, "opened {opened}, replied {replied}");
    drop(relay);
}

#[test]
fn a_mod_not_among_the_askers_is_refused() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events: moonframe_providers::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let host = Handle::new("media", std::path::Path::new("."), Data::Nil, events);
    let mut relay = Relay {
        askers: ["editor"].into_iter().collect(),
        ..Relay::default()
    };
    relay.receive(
        &host,
        "intruder",
        from_json(&json!({ "probe": "/Users/me/voice.wav" })).unwrap(),
    );
    let seen = seen.lock().unwrap();
    let [Event::Sent { to, msg, .. }] = &seen[..] else {
        panic!("expected one refusal, got {} events", seen.len());
    };
    assert_eq!(to, "intruder");
    assert!(
        to_json(msg)["media"]["error"]
            .as_str()
            .unwrap()
            .contains("askers")
    );
    assert!(
        relay.engine.is_none() && relay.building.is_none(),
        "nothing started for it"
    );
}

#[test]
fn a_listed_component_only_plays_a_clip() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().canonicalize().unwrap();
    std::fs::write(real.join("a.mp4"), "").unwrap();
    moonframe_providers::given::give("window-3", &real.join("a.mp4"));
    let path = real.join("a.mp4");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events: moonframe_providers::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let host = Handle::new("media", std::path::Path::new("."), Data::Nil, events);
    let mut relay = Relay {
        components: ["window-*/clip-editor"].into_iter().collect(),
        // No engine is started: a failure a moment ago holds it off.
        retry: Some(Instant::now() + Duration::from_secs(60)),
        ..Relay::default()
    };
    let mut ask = |from: &str, message: Value| {
        relay.receive(&host, from, from_json(&message).unwrap());
        let refused = !std::mem::take(&mut *seen.lock().unwrap()).is_empty();
        (refused, relay.document.is_some(), relay.waiting.len())
    };
    let clip = json!({ "clip": { "path": path } });
    let player = "window-3#shown/clip-editor#a";
    assert_eq!(ask("window-3", clip.clone()), (true, false, 0));
    for message in [
        json!({ "export": { "path": "/a.mp4" } }),
        json!({ "open": { "tracks": [] } }),
        json!({ "clip": { "path": path }, "open": { "tracks": [] } }),
        // Not a file the user gave.
        json!({ "clip": { "path": real.join("b.mp4") } }),
        json!({}),
        json!(3),
    ] {
        assert_eq!(ask(player, message.clone()), (true, false, 0), "{message}");
    }
    assert_eq!(ask(player, clip), (false, true, 0));
    // A still waits for the engine; a word to play does not.
    assert_eq!(ask(player, json!("play")), (false, true, 0));
    for control in [
        json!({ "rate": 1.5 }),
        json!({ "step": 1 }),
        json!({ "scrub": 2.0 }),
        json!({ "loop": { "from": 0.5, "to": 2.5 } }),
        json!({ "peaks": { "path": path, "rate": 50 } }),
    ] {
        assert_eq!(ask(player, control.clone()), (false, true, 0), "{control}");
    }
    let still = json!({ "still": { "path": path, "at": 1 } });
    assert_eq!(ask(player, still), (false, true, 1));
    assert_eq!(ask(player, json!("close")), (false, false, 1));
}

#[test]
fn wildcard_clip_editor_allows_plugins_and_isolates_their_files() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().canonicalize().unwrap();
    let path = real.join("cut.mp4");
    std::fs::write(&path, "").unwrap();
    moonframe_providers::given::give("studio#shown/studio-film#film/clip-editor#main", &path);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events: moonframe_providers::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let host = Handle::new("media", std::path::Path::new("."), Data::Nil, events);
    let mut relay = Relay {
        components: ["**/clip-editor"].into_iter().collect(),
        retry: Some(Instant::now() + Duration::from_secs(60)),
        ..Relay::default()
    };
    let clip = json!({ "clip": { "path": path } });
    let mut ask = |from: &str, message: Value| {
        relay.receive(&host, from, from_json(&message).unwrap());
        std::mem::take(&mut *seen.lock().unwrap())
    };
    // Installed plugin drawing built-in clip-editor (even inside a helper component) works.
    assert!(
        ask(
            "studio#shown/studio-film#film/clip-editor#main",
            clip.clone()
        )
        .is_empty()
    );
    // Another plugin does not get studio's picked file: asked to pick its own.
    let other_reply = ask("other#shown/clip-editor#a", clip.clone());
    assert!(matches!(
        &other_reply[..],
        [Event::Sent { to, msg, .. }]
            if to == "other#shown/clip-editor#a" && to_json(msg)["media"]["ask"].is_array()
    ));
    // Confined mods (`received:`, `scratch:`, `acme:`) and non-leaf senders are refused.
    for denied in [
        "studio",
        "studio#shown/clip-editor#main/evil#x",
        "received:c1#shown/clip-editor#a",
        "scratch:notes/clip-editor#a",
        "acme:studio#shown/clip-editor#a",
    ] {
        let reply = ask(denied, clip.clone());
        assert!(
            matches!(
                &reply[..],
                [Event::Sent { to, msg, .. }]
                    if to == denied && to_json(msg)["media"]["error"].as_str().unwrap().contains("askers")
            ),
            "{denied}: {reply:?}"
        );
    }
}

#[test]
fn a_component_saves_only_what_it_opened() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().canonicalize().unwrap();
    let path = real.join("a.mp4");
    std::fs::write(&path, "").unwrap();
    moonframe_providers::given::give("window-5", &path);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events: moonframe_providers::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let host = Handle::new("media", std::path::Path::new("."), Data::Nil, events);
    let mut relay = Relay {
        components: ["window-*/clip-editor"].into_iter().collect(),
        // No engine is started: a failure a moment ago holds it off.
        retry: Some(Instant::now() + Duration::from_secs(60)),
        ..Relay::default()
    };
    let (own, other) = ("window-5/clip-editor#a", "window-6/clip-editor#a");
    // Only refusals: a save that is allowed makes a folder in Movies.
    let refused = |relay: &mut Relay, from: &str| {
        assert!(!relay.opened_by(host.origin(), from));
        seen.lock().unwrap().clear();
        let save = json!({ "save": { "name": "a" } });
        relay.receive(&host, from, from_json(&save).unwrap());
        let seen = seen.lock().unwrap();
        matches!(&seen[..], [Event::Sent { to, msg, .. }] if to == from
            && to_json(msg)["media"]["error"].as_str().unwrap().contains("another video"))
    };
    // Nothing is open.
    assert!(refused(&mut relay, own));
    let clip = from_json(&json!({ "clip": { "path": path } })).unwrap();
    relay.receive(&host, own, clip);
    // The engine is told which file that is.
    let line: Value = serde_json::from_str(relay.document.as_ref().unwrap()).unwrap();
    assert_eq!(line["real"][path.to_str().unwrap()], json!(path));
    assert!(refused(&mut relay, other));
    assert!(relay.saved.last(host.origin(), other).is_none());
    assert!(relay.opened_by(host.origin(), own));
    relay.receive(&host, own, from_json(&json!("close")).unwrap());
    assert!(refused(&mut relay, own));
}

#[test]
fn it_waits_to_be_asked_when_told_to() {
    let settings = from_json(&json!({ "wait": true })).unwrap();
    let host = Handle::new(
        "media",
        std::path::Path::new("."),
        settings,
        Arc::new(|_| {}),
    );
    let mut relay = Relay::default();
    relay.start(&host).unwrap();
    relay.tick(&host);
    assert!(relay.engine.is_none() && relay.building.is_none() && relay.retry.is_none());
}

#[test]
fn closing_forgets_the_document_an_engine_would_be_handed() {
    let host = Handle::new(
        "media",
        std::path::Path::new("."),
        Data::Nil,
        Arc::new(|_| {}),
    );
    let mut relay = Relay {
        askers: ["editor"].into_iter().collect(),
        // No engine is started: a failure a moment ago holds it off.
        retry: Some(Instant::now() + Duration::from_secs(60)),
        ..Relay::default()
    };
    relay.receive(
        &host,
        "editor",
        from_json(&json!({ "open": { "tracks": [] } })).unwrap(),
    );
    assert!(relay.document.is_some());
    relay.receive(&host, "editor", from_json(&json!("close")).unwrap());
    assert!(relay.document.is_none());
}

#[test]
fn failures_in_a_row_wait_longer() {
    let host = Handle::new(
        "media",
        std::path::Path::new("."),
        Data::Nil,
        Arc::new(|_| {}),
    );
    let mut relay = Relay::default();
    for expected in [500, 1000, 2000] {
        relay.started = Some(Instant::now());
        relay.failed(&host, "stopped".into());
        assert_eq!(relay.wait, Duration::from_millis(expected));
    }
}

#[cfg(unix)]
#[test]
fn an_engine_without_its_ffmpeg_asks_for_it_and_looks_again() {
    let dir = tempfile::tempdir().unwrap();
    let engine = dir.path().join("engine");
    // As macOS stops a program whose library is gone; then one that runs.
    let write = |script: &str| {
        std::fs::write(&engine, format!("#!/bin/sh\n{script}\n")).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        std::fs::set_permissions(&engine, mode).unwrap();
    };
    write(
        "echo 'Library not loaded: /opt/homebrew/opt/ffmpeg@7/lib/libavutil.59.dylib' >&2; exit 1",
    );
    let seen = Arc::new(Mutex::new(Vec::new()));
    let events: moonframe_providers::Events = {
        let seen = Arc::clone(&seen);
        Arc::new(move |event| seen.lock().unwrap().push(event))
    };
    let host = Handle::new("media", std::path::Path::new("."), Data::Nil, events);
    let said = |what: &str| {
        seen.lock().unwrap().iter().any(|event| {
            matches!(event, Event::Published { data, .. } if to_json(data)["state"] == json!(what))
        })
    };
    let mut relay = Relay {
        components: ["window-*/clip-editor"].into_iter().collect(),
        ..Relay::default()
    };
    relay.spawn(&host, &engine);
    relay.waiting.push(json!({ "still": 1 }).to_string());
    let until = Instant::now() + Duration::from_secs(10);
    while !relay.missing && Instant::now() < until {
        relay.tick(&host);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(relay.missing && said("missing") && !said("failed"));
    // It stays so, and the picture asked for is kept.
    relay.tick(&host);
    assert!(relay.engine.is_none() && relay.waiting.len() == 1);
    // Installed: the engine starts, is asked for the picture and answers.
    write("read line; echo '{\"publish\":{\"state\":\"here\"}}'; cat > /dev/null");
    relay.missing = false;
    relay.spawn(&host, &engine);
    while !said("here") && Instant::now() < until {
        thread::sleep(Duration::from_millis(5));
    }
    relay.tick(&host);
    assert!(said("here") && relay.waiting.is_empty());
}
