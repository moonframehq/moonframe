//! Drive the checked Luau tree with the same messages as GPUI.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use {
    super::*,
    moonframe_core::{
        Held, Input, Node, Pointer, PointerPhase, Pressed, Stack, TextOf, Travel, Workspace,
    },
    std::time::Instant,
};

#[path = "restart.rs"]
mod restart;

struct Scene {
    app: Workspace,
    desk: Desk,
}

fn find<T>(node: &Node, f: &impl Fn(&Node) -> Option<T>) -> Option<T> {
    f(node).or_else(|| match node {
        Node::Stack(stack) => stack.children.iter().find_map(|n| find(n, f)),
        _ => None,
    })
}

impl Scene {
    fn open() -> Self {
        let mut scene = Self {
            app: Workspace::open(directory(), false),
            desk: Desk::new(),
        };
        scene.publish();
        scene
    }

    fn publish(&mut self) {
        self.app.set_host("meridian", self.desk.snapshot());
        assert!(self.app.problems().is_empty(), "{:?}", self.app.problems());
        let diagnostics = self.app.shell().view_diagnostics(SHELL);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    fn send(&mut self, to: Option<&str>, msg: Data) {
        self.app.send(SHELL, to.unwrap_or(SHELL), msg);
        let mut changed = false;
        for (target, from, msg) in self.app.take_outbox() {
            assert_eq!(target, "meridian");
            assert_eq!(from, SHELL);
            changed |= self.desk.event(&msg);
        }
        if changed {
            self.publish();
        }
    }

    fn pointer(&self, matches: impl Fn(&Stack, &Data) -> bool) -> Pointer {
        find(self.app.shell().view().unwrap(), &|n| {
            let Node::Stack(stack) = n else {
                return None;
            };
            let p = stack.pointer.as_deref()?;
            matches(stack, p.press.as_ref()?).then(|| p.clone())
        })
        .expect("visible interactive control")
    }

    fn keyed(&self, key: &str) -> Pointer {
        self.pointer(|s, _| s.key.as_deref() == Some(key))
    }

    fn press(&mut self, p: &Pointer, phase: PointerPhase, dx: f32, dy: f32) {
        let travel = Travel {
            x: 0.5 + dx / 100.,
            y: 0.5 + dy / 20.,
            width: 100.,
            height: 20.,
            dx,
            dy,
        };
        let msg = p
            .press_message(phase, &travel, "left", 1, Held::default())
            .unwrap();
        self.send(p.to.as_deref(), msg);
    }

    fn click(&mut self, key: &str, value: Data) {
        let p = self.pointer(|_, msg| msg.get(key) == Some(&value));
        self.press(&p, PointerPhase::Down, 0., 0.);
        self.press(&p, PointerPhase::Up, 0., 0.);
    }

    fn input(&self, id: &str) -> Input {
        find(self.app.shell().view().unwrap(), &|n| match n {
            Node::Input(field) if field.id.as_deref() == Some(id) => Some(field.clone()),
            _ => None,
        })
        .unwrap()
    }

    fn edit(&mut self, id: &str, text: &str) {
        let input = self.input(id);
        self.send(
            None,
            Input::message_at(input.change.as_ref().unwrap(), text, text.len()),
        );
    }

    fn key(&mut self, key: &str) {
        let shift = key.starts_with("shift-");
        let key = key.strip_prefix("shift-").unwrap_or(key);
        let pressed = Pressed {
            key,
            text: None,
            cmd: key != "escape",
            ctrl: false,
            alt: false,
            shift,
        };
        let msg = self
            .app
            .shell()
            .keys()
            .unwrap()
            .message(None, &pressed, true, false)
            .unwrap()
            .clone();
        self.send(None, msg);
    }
}

#[test]
fn pull_reverse_cancel_and_release_at_half() {
    use PointerPhase::*;
    let mut scene = Scene::open();
    let p = scene.keyed("front");
    scene.press(&p, Down, 0., 0.);
    scene.press(&p, Move, 0., 900.);
    assert_eq!(scene.desk.layout.offset_y(), 780);
    let edge = scene.keyed("front");
    assert_eq!(edge.press.as_ref().unwrap().get("originY"), Some(&int(779)));
    scene.press(&edge, Move, 0., 200.);
    let l = &scene.desk.layout;
    assert_eq!(
        l.hit_test(Point::new(100, 199)).unwrap().window,
        Some(WindowId(4))
    );
    assert_eq!(l.hit_test(Point::new(100, 200)).unwrap().screen, ART);
    scene.press(&p, Up, 0., 389.);
    assert_eq!(scene.desk.layout.front(), Some(ART));
    scene.press(&p, Down, 0., 0.);
    scene.key("escape");
    scene.press(&p, Up, 0., 500.);
    assert_eq!(scene.desk.layout.front(), Some(ART));
    scene.press(&p, Down, 0., 0.);
    scene.press(&p, Up, 0., 390.);
    assert_eq!(scene.desk.layout.front(), Some(SOUND));
}

#[test]
fn controls_and_edits_survive_split_and_cycle() {
    let mut scene = Scene::open();
    scene.edit("press", "印刷 · side A");
    scene.click("print", int(3));
    scene.key("k");
    scene.click("track", int(2));
    scene.click("seek", true.into());
    assert_eq!(scene.desk.layout.focused(), Some(WindowId(4)));
    scene.key("j");
    scene.edit("log", "North pier");
    scene.key("j");
    assert_eq!(scene.input("press").value.as_deref(), Some("印刷 · side A"));
    assert!(
        scene
            .app
            .drawn_text(&TextOf::Mod(SHELL.into()))
            .unwrap()
            .contains("Lagoon   /   LT–03")
    );
    scene.key("j");
    assert_eq!(scene.input("log").value.as_deref(), Some("North pier"));
    let deck = scene.desk.sound.snapshot();
    assert_eq!(deck.get("track"), Some(&int(2)));
    assert_eq!(deck.get("ms"), Some(&int(8000)));
    assert!(!scene.desk.needs_tick());
}

#[test]
fn tab_raises_moves_and_stays_reachable() {
    use PointerPhase::*;
    let mut scene = Scene::open();
    let p = scene.keyed("window-2");
    scene.press(&p, Down, 0., 0.);
    scene.press(&p, Move, -200., 42.);
    scene.press(&p, Up, -340., 52.);
    let l = &scene.desk.layout;
    let r = l.window_rect(WindowId(2)).unwrap();
    assert_eq!(r.x, scene.desk.frames()[1].2.x - 340);
    assert_eq!(
        l.hit_test(Point::new(r.x + 10, r.y + 12)).unwrap().window,
        Some(WindowId(2))
    );
    assert_eq!(l.focused(), Some(WindowId(2)));
    scene.key("j");
    scene.key("j");
    assert_eq!(scene.desk.layout.window_rect(WindowId(2)), Some(r));
    scene.send(
        None,
        Data::map([
            ("action", "resize".into()),
            ("width", int(800)),
            ("height", int(600)),
        ]),
    );
    scene.click("action", "arrange".into());
    assert_eq!(
        scene.desk.layout.window_rect(WindowId(2)),
        Some(scene.desk.frames()[1].2)
    );
}

#[test]
#[ignore = "timing, run alone with --ignored --nocapture"]
fn drag_latency() {
    use PointerPhase::*;
    let mut scene = Scene::open();
    let p = scene.keyed("front");
    scene.press(&p, Down, 0., 0.);
    let mut times = Vec::new();
    for i in 0..330 {
        let start = Instant::now();
        scene.press(&p, Move, 0., 100. + (i % 250) as f32);
        if i >= 30 {
            times.push(start.elapsed());
        }
    }
    times.sort();
    println!(
        "300 drag steps, core dispatch through Luau tree, p50 {:?} p95 {:?} p99 {:?} max {:?}, {} over 8.33 ms",
        times[150],
        times[285],
        times[297],
        times[299],
        times.iter().filter(|t| t.as_micros() > 8330).count()
    );
    assert_eq!(scene.desk.layout.offset_y(), 179);
}

#[test]
fn launch_from_a_note_by_key_and_pointer_then_dismiss_without_rotating() {
    let mut scene = Scene::open();
    scene.key("3");
    assert!(scene.input("press").focus);
    scene.edit("press", "Keep this draft");
    scene.key("l");
    assert_eq!(scene.desk.menu, "launcher");
    scene.key("escape");
    assert_eq!(scene.desk.layout.focused(), Some(WindowId(3)));
    scene.click("action", "launcher".into());
    let recorder = scene
        .pointer(|_, m| m.get("action") == Some(&"launch".into()) && m.get("id") == Some(&int(4)));
    scene.press(&recorder, PointerPhase::Down, 0., 0.);
    assert_eq!(scene.desk.layout.front(), Some(SOUND));
    assert_eq!(scene.desk.layout.focused(), Some(WindowId(4)));
    scene.key("l");
    scene.key("3");
    assert_eq!(scene.desk.menu, "");
    assert_eq!(
        scene.input("press").value.as_deref(),
        Some("Keep this draft")
    );
}

#[test]
fn stage_then_change_selection_load_original_once_and_remove() {
    let mut scene = Scene::open();
    scene.key("k");
    scene.click("track", int(2));
    scene.click("action", "stage".into());
    let load = scene.pointer(|_, m| m.get("action") == Some(&"load".into()));
    let reference = load.press.as_ref().unwrap().get("item").unwrap().clone();
    scene.key("escape");
    assert!(scene.desk.layout.dragging());
    scene.click("track", int(3));
    scene.key("3");
    assert_eq!(scene.desk.sound.track(), 2);
    assert!(!scene.desk.pinned);
    scene.key("b");
    scene.click("action", "load".into());
    assert_eq!(scene.desk.sound.track(), 1);
    assert_eq!(scene.desk.layout.focused(), Some(WindowId(3)));
    assert!(!scene.desk.needs_tick());
    assert!(scene.desk.mounted_visible());
    scene.key("b");
    scene.click("action", "remove".into());
    assert_eq!(
        scene.desk.snapshot().get("items"),
        Some(&Data::List(vec![]))
    );
    scene.key("escape");
    let seek =
        scene.pointer(|_, m| m.get("op") == Some(&"seek".into()) && m.get("mount").is_some());
    scene.press(&seek, PointerPhase::Down, 0., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(8000)));
    assert_eq!(scene.desk.layout.focused(), Some(WindowId(3)));
    scene.press(&seek, PointerPhase::Down, -25., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(8000)));
    scene.send(
        None,
        Data::map([("action", "load".into()), ("item", reference)]),
    );
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(8000)));
    assert_eq!(scene.desk.notice, "Recording unavailable");
}

#[test]
fn mount_is_live_in_both_views_and_inert_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let dir = moonframe_desktop::private_folder(&root.path().join("meridian")).unwrap();
    let mut scene = Scene::open();
    scene.desk.restore(Some(dir.clone()));
    scene.key("k");
    scene.click("action", "pin".into());
    scene.click("seek", true.into());
    let projection = scene.desk.snapshot();
    let tool = projection.get("tool").unwrap();
    assert_eq!(tool.get("sound"), projection.get("sound"));
    let stale =
        scene.pointer(|_, m| m.get("op") == Some(&"stop".into()) && m.get("mount").is_some());
    scene.click("action", "collapse".into());
    assert_eq!(scene.desk.snapshot().get("tool"), Some(&Data::Nil));
    scene.press(&stale, PointerPhase::Down, 0., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(8000)));
    scene.click("action", "collapse".into());
    let stop =
        scene.pointer(|_, m| m.get("op") == Some(&"stop".into()) && m.get("mount").is_some());
    scene.press(&stop, PointerPhase::Down, 0., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(0)));
    scene.click("action", "close".into());
    assert!(!mount::restore(&dir));
    scene.click("action", "pin".into());
    let seek =
        scene.pointer(|_, m| m.get("op") == Some(&"seek".into()) && m.get("mount").is_some());
    let files = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(files, [vec![b'1']]);
    drop(scene);
    let mut fresh = Scene::open();
    fresh.desk.restore(Some(dir));
    fresh.publish();
    assert!(fresh.desk.pinned);
    assert!(fresh.desk.controls.is_none());
    assert_eq!(
        fresh.desk.snapshot().get("items"),
        Some(&Data::List(vec![]))
    );
    assert_eq!(fresh.desk.layout.focused(), Some(WindowId(1)));
    fresh.click("action", "pin".into());
    fresh.press(&seek, PointerPhase::Down, 0., 0.);
    assert_eq!(fresh.desk.sound.snapshot().get("ms"), Some(&int(0)));
    assert!(!fresh.desk.needs_tick());
}

fn mounted_playback() -> (Scene, impl Fn(usize)) {
    let mut scene = Scene::open();
    let advance = sound::tests::fake_output(&mut scene.desk.sound);
    scene.key("k");
    scene.click("action", "pin".into());
    scene.key("k");
    scene.click("op", "resume".into());
    assert!(scene.desk.sound.playing());
    (scene, advance)
}

#[test]
fn progress_between_drawing_and_pressing_preserves_exactly_one_command() {
    for op in ["pause", "stop", "seek"] {
        let (mut scene, advance) = mounted_playback();
        let click = scene.pointer(|_, m| m.get("op") == Some(&op.into()));
        let other = scene.pointer(|_, m| m.get("op") == Some(&"seek".into()));
        for ms in [100, 200, 300] {
            advance(ms);
            assert!(scene.desk.poll());
        }
        // The provider has delivered newer projections, but GPUI still has the old buttons.
        scene.press(&click, PointerPhase::Down, 0., 0.);
        let state = scene.desk.sound.snapshot();
        let expected = match op {
            "pause" => 300,
            "stop" => 0,
            _ => 8000,
        };
        assert_eq!(state.get("ms"), Some(&int(expected)), "{op}");
        assert_eq!(scene.desk.sound.playing(), op == "seek", "{op}");
        scene.press(&other, PointerPhase::Down, -25., 0.);
        scene.press(&click, PointerPhase::Down, -25., 0.);
        assert_eq!(scene.desk.sound.snapshot(), state, "{op} replay");
    }
}

#[test]
fn completion_studio_seek_and_replacement_mount_invalidate_old_buttons() {
    let (mut scene, advance) = mounted_playback();
    let seek = scene.pointer(|_, m| m.get("op") == Some(&"seek".into()));
    scene.key("k");
    scene.click("seek", true.into());
    scene.press(&seek, PointerPhase::Down, -25., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(8000)));
    scene.key("k");
    let stop = scene.pointer(|_, m| m.get("op") == Some(&"stop".into()));
    advance(sound::DURATION_MS);
    assert!(scene.desk.poll());
    scene.press(&stop, PointerPhase::Down, 0., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(16000)));
    scene.publish();
    let old = scene.pointer(|_, m| m.get("op") == Some(&"seek".into()));
    scene.click("action", "close".into());
    scene.key("k");
    scene.click("action", "pin".into());
    scene.press(&old, PointerPhase::Down, 0., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(16000)));
}

fn cover_strip(desk: &mut Desk) {
    for (id, x) in [(2, 400), (1, 0), (3, 617)] {
        desk.layout.move_window(WindowId(id), Point::new(x, 60));
        desk.layout.raise(WindowId(id));
    }
    desk.event(&Data::map([("action", "focus".into()), ("id", int(1))]));
}

#[test]
fn two_windows_hide_progress_until_a_single_pixel_column_is_exposed() {
    let (mut scene, advance) = mounted_playback();
    let desk = &mut scene.desk;
    cover_strip(desk);
    advance(100);
    assert!(!desk.poll());
    assert!(!desk.mounted_visible());
    assert_eq!(desk.snapshot().get("tool"), Some(&Data::Nil));
    let edge = desk.layout.window_rect(WindowId(1)).unwrap().width;
    desk.layout.move_window(WindowId(3), Point::new(edge, 60));
    assert!(!desk.mounted_visible());
    desk.layout
        .move_window(WindowId(3), Point::new(edge + 1, 60));
    assert!(desk.mounted_visible());
    advance(200);
    assert!(desk.poll());
    let published = desk.snapshot();
    assert_eq!(
        published.get("tool").unwrap().get("sound"),
        published.get("sound")
    );
}

#[test]
#[ignore = "timing, run alone with --ignored --nocapture"]
fn mounted_progress_latency() {
    let (mut scene, advance) = mounted_playback();
    for covered in [false, true] {
        if covered {
            cover_strip(&mut scene.desk);
        }
        let mut times = Vec::new();
        let mut publications = 0;
        for i in 1..=330 {
            advance(i * 10 + usize::from(covered) * 3300);
            let start = Instant::now();
            let changed = scene.desk.poll();
            if changed {
                scene.publish();
            }
            if i > 30 {
                times.push(start.elapsed());
                publications += usize::from(changed);
            }
        }
        times.sort();
        println!(
            "300 ticks covered={covered} publications={publications} p50 {:?} p95 {:?} p99 {:?} max {:?}, {} over 8.33 ms",
            times[150],
            times[285],
            times[297],
            times[299],
            times.iter().filter(|t| t.as_micros() > 8330).count()
        );
    }
}

#[test]
fn paused_buttons_expire_on_hide_even_without_a_progress_tick() {
    let mut scene = Scene::open();
    scene.key("k");
    scene.click("action", "pin".into());
    scene.key("k");
    let seek = |scene: &Scene| scene.pointer(|_, m| m.get("op") == Some(&"seek".into()));
    let original = seek(&scene);
    scene.click("action", "collapse".into());
    scene.click("action", "collapse".into());
    scene.press(&original, PointerPhase::Down, 0., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(0)));
    let expanded = seek(&scene);
    cover_strip(&mut scene.desk);
    assert!(!scene.desk.mounted_visible());
    scene.publish();
    scene.click("action", "arrange".into());
    assert!(scene.desk.mounted_visible());
    scene.press(&expanded, PointerPhase::Down, 0., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(0)));
    let fresh = seek(&scene);
    scene.press(&fresh, PointerPhase::Down, 0., 0.);
    scene.press(&fresh, PointerPhase::Down, -25., 0.);
    assert_eq!(scene.desk.sound.snapshot().get("ms"), Some(&int(8000)));
    assert!(!scene.desk.needs_tick());
}

#[test]
fn overlapping_windows_match_per_pixel_hit_testing() {
    let mut desk = Desk::new();
    let tool = WindowId(2);
    desk.layout
        .set_window_rect(tool, Rect::new(4, 60, 8, TAB + 8));
    desk.layout.raise(WindowId(1));
    desk.layout.raise(WindowId(3));
    // Sweep two 8×8 covers in from opposite corners. M01 hit testing is
    // independent of the rectangle subtraction used to gate publication.
    let top = 60 + TAB;
    for a in 0..64 {
        let left = Rect::new(4 - a % 8, top - a / 8, 8, 8);
        desk.layout.set_window_rect(WindowId(1), left);
        for b in 0..64 {
            let right = Rect::new(4 + b % 8, top + b / 8, 8, 8);
            desk.layout.set_window_rect(WindowId(3), right);
            let expected = (top..top + 8).any(|y| {
                (4..12)
                    .any(|x| desk.layout.hit_test(Point::new(x, y)).unwrap().window == Some(tool))
            });
            assert_eq!(
                desk.exposed(ART, tool, mount::HEIGHT),
                expected,
                "{left:?} {right:?}"
            );
        }
    }
}
