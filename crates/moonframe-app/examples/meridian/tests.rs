//! Drive the checked Luau tree with the same messages as GPUI.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use {
    super::*,
    moonframe_core::{
        Held, Input, Node, Pointer, PointerPhase, Pressed, Stack, TextOf, Travel, Workspace,
    },
    std::time::Instant,
};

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
        let pressed = Pressed {
            key,
            text: None,
            cmd: key != "escape",
            ctrl: false,
            alt: false,
            shift: false,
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
        "300 drag steps, core dispatch through Luau tree, p50 {:?} p95 {:?} max {:?}",
        times[150], times[285], times[299]
    );
    assert_eq!(scene.desk.layout.offset_y(), 179);
}
