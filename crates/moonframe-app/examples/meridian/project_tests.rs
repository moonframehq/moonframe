//! Real key maps, captured pointer callbacks and private per-owner checkpoints.
use {
    super::*,
    PointerPhase::{Down, Move, Up},
};

fn split() -> Scene {
    let mut scene = Scene::open();
    scene.key("3");
    scene.edit("press", "Keep vermilion");
    scene.key("k");
    scene.click("track", int(2));
    assert!(scene.input("press").focus);
    scene
}

fn offset(scene: &Scene, play: bool) -> (f32, f32) {
    // Scene::press starts at (50, 10) inside the Clips header.
    let source = scene
        .desk
        .layout
        .visible_windows(SOUND)
        .find(|w| w.id == WindowId(5))
        .unwrap()
        .rect;
    let c = scene.desk.carry.unwrap().snapshot();
    let x = number(
        &c,
        if play {
            "playX"
        } else {
            "x"
        },
    ) + number(&c, "width") / 2;
    let y = number(&c, "y") + number(&c, "height") / 2;
    ((x - source.x - 51) as f32, (y - source.y - TAB - 11) as f32)
}

#[test]
fn cancel_then_drop_on_play_once_with_the_editor_live() {
    let mut scene = split();
    let starts = sound::tests::starts(&mut scene.desk.sound);
    let p = scene.keyed("carry");
    scene.press(&p, Down, 0., 0.);
    let (x, y) = offset(&scene, true);
    scene.press(&p, Move, x, y);
    assert_eq!(
        scene.desk.carry.unwrap().snapshot().get("overPlay"),
        Some(&true.into())
    );
    scene.key("escape");
    scene.press(&p, Up, x, y);
    assert!(scene.input("press").focus);
    assert!(scene.desk.layout.dragging());
    assert_eq!(starts(), 0);
    assert!(!scene.desk.pinned);
    assert!(sound::tests::imported(&scene.desk.sound).is_none());
    let fresh = scene.keyed("carry");
    scene.press(&fresh, Down, 0., 0.);
    scene.press(&p, Up, x, y);
    assert!(scene.desk.carry.is_some());
    scene.press(&fresh, Move, x, y);
    scene.edit("press", "Keep vermilion · 印刷");
    scene.press(&fresh, Up, x, y);
    scene.press(&fresh, Up, x, y);
    assert_eq!(starts(), 1);
    assert_eq!(
        sound::tests::imported(&scene.desk.sound).unwrap(),
        sound::samples(1)
    );
    assert!(scene.desk.mounted_visible());
    assert_eq!(scene.desk.menu, "");
    assert_eq!(
        scene.desk.snapshot().get("items"),
        Some(&Data::List(vec![]))
    );
    assert!(scene.input("press").focus);
    scene.key("k");
    assert!(scene.input("press").focus);
    assert_eq!(
        scene.input("press").value.as_deref(),
        Some("Keep vermilion · 印刷")
    );
    assert_eq!(
        scene.desk.layout.window_rect(WindowId(3)),
        Some(scene.desk.frames()[2].2)
    );
}

#[test]
fn pointer_miss_pin_and_restart_retire_the_press_and_keep_existing_items() {
    let mut scene = split();
    scene.key("shift-s");
    scene.key("escape");
    let items = scene.desk.snapshot().get("items").unwrap().clone();
    let p = scene.keyed("carry");
    scene.press(&p, Down, 0., 0.);
    let (x, y) = offset(&scene, false);
    scene.press(&p, Move, x, y);
    scene.press(&p, Up, 0., 0.);
    assert!(!scene.desk.pinned);
    let p = scene.keyed("carry");
    scene.press(&p, Down, 0., 0.);
    scene.press(&p, Up, x, y);
    assert!(scene.desk.mounted_visible());
    assert!(!scene.desk.needs_tick());
    assert_eq!(scene.desk.snapshot().get("items"), Some(&items));
    let p = scene.keyed("carry");
    scene.press(&p, Down, 0., 0.);
    let (x, y) = offset(&scene, true);
    scene.key("shift-r");
    scene.press(&p, Up, x, y);
    assert!(scene.desk.carry.is_none());
    assert!(scene.desk.controls.is_none());
    assert!(!scene.desk.needs_tick());
}

#[test]
fn keyboard_pickup_from_an_input_and_explicit_play() {
    let mut scene = Scene::open();
    let starts = sound::tests::starts(&mut scene.desk.sound);
    scene.key("3");
    scene.key("k");
    scene.key("shift-c");
    assert_eq!(scene.desk.sound.track(), 1);
    scene.key("shift-d");
    scene.key("escape");
    scene.key("shift-p");
    assert!(!scene.desk.pinned);
    scene.key("shift-d");
    scene.key("shift-i");
    assert!(scene.desk.mounted_visible());
    assert_eq!(starts(), 0);
    scene.key("shift-d");
    scene.key("shift-p");
    scene.key("shift-p");
    assert_eq!(starts(), 1);
    assert!(scene.input("press").focus);
    assert!(scene.desk.needs_tick());
}

fn reopen(dir: &std::path::Path) -> Scene {
    let mut scene = Scene::open();
    scene.desk.restore(Some(dir.to_owned()));
    scene.publish();
    scene
}

#[test]
fn escape_during_divider_drag_keeps_split_closed_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let dir = moonframe_desktop::private_folder(&root.path().join("project")).unwrap();
    let checkpoint = || std::fs::read(dir.join("artwork.json")).unwrap();
    let mut scene = reopen(&dir);
    scene.key("k");
    let split = checkpoint();
    let divider = scene.keyed("front");
    scene.press(&divider, Down, 0., 0.);
    scene.press(&divider, Move, 0., 80.);
    assert!(scene.desk.pulling);
    assert_eq!(checkpoint(), split);

    scene.key("escape");
    assert!(!scene.desk.layout.dragging());
    let closed = checkpoint();
    scene.press(&divider, Up, 0., 80.);
    assert_eq!(checkpoint(), closed);
    drop(scene);

    let fresh = reopen(&dir);
    assert_eq!(fresh.desk.layout.front(), Some(ART));
    assert!(!fresh.desk.layout.dragging());
}

#[test]
fn independent_live_checkpoints_restore_without_replaying_or_reconnecting() {
    let root = tempfile::tempdir().unwrap();
    let dir = moonframe_desktop::private_folder(&root.path().join("project")).unwrap();
    let mut scene = reopen(&dir);
    let starts = sound::tests::starts(&mut scene.desk.sound);
    scene.edit("press", "紙 · Warm stock");
    scene.click("print", int(3));
    scene.click("zoom", true.into());
    let p = scene.keyed("window-2");
    scene.press(&p, Down, 0., 0.);
    scene.press(&p, Move, -70., 15.);
    scene.press(&p, Up, -70., 15.);
    let origin = scene.desk.layout.window_rect(WindowId(2));
    scene.key("6");
    scene.edit("log", "Pier");
    scene.key("shift-r");
    scene.edit("log", "Pier · take two");
    scene.key("3");
    scene.key("k");
    scene.key("shift-c");
    let starts2 = sound::tests::starts(&mut scene.desk.sound);
    scene.key("shift-d");
    scene.key("shift-p");
    assert_eq!((starts(), starts2()), (0, 1));
    scene.key("shift-s");
    let studio = scene.desk.studio().to_owned();
    for owner in ["studio", "artwork"] {
        let json = std::fs::read_to_string(dir.join(format!("{owner}.json"))).unwrap();
        for forbidden in [
            &studio[..],
            "Warm stock",
            "Pier",
            "mount",
            "grant",
            "playing",
            "audio/wav",
        ] {
            assert!(!json.contains(forbidden));
        }
    }
    drop(scene);
    let mut fresh = reopen(&dir);
    fresh.send(
        None,
        Data::map([
            ("action", "resize".into()),
            ("width", int(1180)),
            ("height", int(759)),
        ]),
    );
    fresh.publish();
    assert_ne!(fresh.desk.studio(), studio);
    assert!(fresh.desk.layout.dragging());
    let restored = fresh.desk.layout.window_rect(WindowId(2));
    assert_eq!(restored.map(|r| (r.x, r.y)), origin.map(|r| (r.x, r.y)));
    assert!(fresh.desk.controls.is_none() && fresh.desk.pinned);
    assert!(!fresh.desk.needs_tick());
    assert_eq!(fresh.desk.sound.track(), 1);
    assert!(sound::tests::imported(&fresh.desk.sound).is_none());
    assert_eq!(
        fresh.desk.snapshot().get("items"),
        Some(&Data::List(vec![]))
    );
    fresh.key("3");
    fresh.key("shift-j");
    assert!(fresh.desk.controls.is_none());
    fresh.key("shift-m");
    assert!(fresh.desk.mounted_visible() && !fresh.desk.needs_tick());
    assert!(fresh.input("press").focus);
    assert_eq!(
        fresh.input("press").value.as_deref(),
        Some("紙 · Warm stock")
    );
    let text = fresh.app.drawn_text(&TextOf::Mod(SHELL.into())).unwrap();
    assert!(text.contains("Lagoon   /   LT–03") && text.contains("178%"));
    fresh.key("6");
    assert_eq!(fresh.input("log").value.as_deref(), Some("Pier · take two"));
}

#[test]
#[ignore = "CPU only, run alone"]
fn carry_latency() {
    let mut scene = split();
    let p = scene.keyed("carry");
    scene.press(&p, Down, 0., 0.);
    let mut times = Vec::new();
    for i in 0..330 {
        let (x, y) = offset(&scene, i % 2 == 0);
        let start = Instant::now();
        scene.press(&p, Move, x, y);
        if i >= 30 {
            times.push(start.elapsed());
        }
    }
    times.sort();
    println!(
        "300 target changes p50 {:?} p95 {:?} p99 {:?}, {} over 8.33 ms",
        times[150],
        times[285],
        times[297],
        times.iter().filter(|t| t.as_micros() > 8330).count()
    );
}

#[test]
fn damaged_studio_checkpoint_cannot_replace_artwork_or_start_playback() {
    let root = tempfile::tempdir().unwrap();
    let dir = moonframe_desktop::private_folder(&root.path().join("project")).unwrap();
    let mut scene = reopen(&dir);
    scene.edit("press", "Keep me");
    scene.click("print", int(3));
    drop(scene);
    let corrupt = br#"{"action":"play","grant":"anything"}"#;
    std::fs::write(dir.join("studio.json"), corrupt).unwrap();
    let mut scene = reopen(&dir);
    assert!(!scene.desk.notice.is_empty());
    assert_eq!(scene.input("press").value.as_deref(), Some("Keep me"));
    assert!(!scene.desk.needs_tick());
    scene.key("k");
    scene.key("shift-c");
    assert_eq!(std::fs::read(dir.join("studio.json")).unwrap(), corrupt);
    assert_eq!(scene.desk.sound.track(), 1);
}

#[test]
fn stale_selection_and_duplicate_pointer_or_key_drop_do_nothing() {
    let mut scene = split();
    let starts = sound::tests::starts(&mut scene.desk.sound);
    let old = scene.keyed("carry");
    scene.key("shift-c");
    scene.press(&old, Down, 0., 0.);
    assert!(scene.desk.carry.is_none());
    scene.key("shift-d");
    let old_play = scene.destination("Play Undertow in Artwork");
    scene.key("escape");
    scene.key("shift-d");
    scene.send(None, old_play);
    assert_eq!(starts(), 0);
    scene.send(None, scene.destination("Play Undertow in Artwork"));
    assert_eq!(starts(), 1);
}

#[test]
#[ignore = "CPU only, run alone"]
fn release_latency() {
    let mut scene = split();
    let starts = sound::tests::starts(&mut scene.desk.sound);
    let mut times = Vec::new();
    for i in 0..101 {
        let p = scene.keyed("carry");
        scene.press(&p, Down, 0., 0.);
        let (x, y) = offset(&scene, true);
        let start = Instant::now();
        scene.press(&p, Up, x, y);
        let elapsed = start.elapsed();
        if i == 0 {
            println!("first Play drop {elapsed:?}");
        } else {
            times.push(elapsed);
        }
        assert_eq!(starts(), i + 1);
    }
    times.sort();
    println!(
        "100 Play drops p50 {:?} p95 {:?} p99 {:?}, {} over 8.33 ms",
        times[49],
        times[94],
        times[98],
        times.iter().filter(|t| t.as_micros() > 8330).count()
    );
}
