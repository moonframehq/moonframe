//! Use the rendered field's wiring while typing. GPUI skips mod keys then.
use super::*;

impl Scene {
    pub(super) fn key(&mut self, key: &str) {
        self.stroke(key, true);
    }

    fn stroke(&mut self, key: &str, mac: bool) {
        let msg = self
            .binding(key, mac)
            .unwrap_or_else(|| panic!("missing {key}"));
        self.send(None, msg);
    }

    fn binding(&self, key: &str, mac: bool) -> Option<Data> {
        let shift = key.starts_with("shift-");
        let key = key.strip_prefix("shift-").unwrap_or(key);
        let pressed = Pressed {
            key,
            text: None,
            cmd: mac && key != "escape",
            ctrl: !mac && key != "escape",
            alt: false,
            shift,
        };
        let shell = self.app.shell();
        if let Some(input) = find(shell.view().unwrap(), &|n| match n {
            Node::Input(field) if field.focus => Some(field.clone()),
            _ => None,
        }) {
            // Mirror moonframe/src/input.rs (pressed and Wiring::send).
            let (_, msg) = input.keys.iter().find(|(chord, _)| {
                chord.key == key
                    && chord.shift == shift
                    && !chord.alt
                    && (chord.cmd || (mac && chord.secondary)) == pressed.cmd
                    && (chord.ctrl || (!mac && chord.secondary)) == pressed.ctrl
            })?;
            return Some(Input::message(
                msg,
                input.value.as_deref().unwrap_or_default(),
            ));
        }
        shell.keys()?.message(None, &pressed, mac, false).cloned()
    }

    fn queued(&mut self, key: &str) -> Data {
        let msg = self.binding(key, true).unwrap();
        self.app.send(SHELL, SHELL, msg);
        let mut messages = self.app.take_outbox().into_iter();
        let (target, from, msg) = messages.next().unwrap();
        assert_eq!(target, "meridian");
        assert_eq!(from, SHELL);
        assert!(messages.next().is_none());
        msg
    }

    fn note(&self, draft: &str) {
        let field = self.input("press");
        assert!(field.focus && field.multiline);
        assert_eq!(field.value.as_deref(), Some(draft));
        assert_eq!(self.desk.layout.focused(), Some(WindowId(3)));
    }

    fn paused_at(&self, ms: i32) {
        let snapshot = self.desk.snapshot();
        let sound = snapshot.get("sound");
        assert_eq!(snapshot.get("tool").unwrap().get("sound"), sound);
        assert_eq!(sound.unwrap().get("ms"), Some(&int(ms)));
        assert!(!self.desk.needs_tick());
    }

    pub(super) fn destination(&self, name: &str) -> Data {
        find(self.app.shell().view().unwrap(), &|node| {
            let Node::Stack(stack) = node else {
                return None;
            };
            let Some(moonframe_core::Action::Send { msg, .. }) = &stack.action else {
                return None;
            };
            (stack.accessible_name() == name).then(|| msg.clone())
        })
        .unwrap_or_else(|| panic!("missing clickable {name}"))
    }
}

#[test]
fn sleeve_from_press_notes_on_both_platform_keymaps() {
    for mac in [true, false] {
        let mut scene = Scene::open();
        let starts = sound::tests::starts(&mut scene.desk.sound);
        scene.stroke("3", mac);
        let draft = "印刷\nCafe\u{301} 🎧";
        scene.edit("press", draft);
        scene.stroke("7", mac);
        scene.stroke("8", mac);
        assert_eq!(scene.desk.project.print, 2);
        assert!(scene.desk.project.zoom);
        scene.note(draft);
        for key in ["k", "shift-c", "shift-d"] {
            scene.stroke(key, mac);
            scene.note(draft);
        }
        scene.destination("Pin Gulls paused in Artwork");
        scene.destination("Play Gulls in Artwork");
        let cancelled = scene.queued("shift-p");
        scene.stroke("escape", mac);
        assert!(scene.desk.carry.is_none() && !scene.desk.pinned);
        scene.stroke("shift-d", mac);
        assert!(!scene.desk.event(&cancelled));
        scene.stroke("shift-i", mac);
        scene.paused_at(0);
        assert_eq!(starts(), 0);
        for key in ["shift-d", "shift-p", "shift-p"] {
            scene.stroke(key, mac);
        }
        assert_eq!(starts(), 1);
        assert!(scene.desk.needs_tick());
        scene.stroke("shift-n", mac);
        scene.paused_at(0);
        scene.stroke("shift-f", mac);
        scene.paused_at(1000);
        let stale = scene.queued("shift-j");
        scene.stroke("shift-g", mac);
        scene.paused_at(2000);
        assert!(!scene.desk.event(&stale));
        scene.stroke("shift-b", mac);
        scene.paused_at(1000);
        let hidden = scene.queued("shift-f");
        scene.stroke("shift-h", mac);
        assert!(!scene.desk.mounted_visible());
        scene.stroke("shift-j", mac);
        assert_eq!(starts(), 1);
        scene.stroke("shift-t", mac);
        scene.stroke("shift-h", mac);
        assert!(!scene.desk.event(&hidden));
        scene.paused_at(0);
        scene.note(draft);
        scene.edit("press", "印刷 · Side B");
        scene.stroke("shift-j", mac);
        assert_eq!(starts(), 2);
        let source = scene.queued("shift-g");
        let mounted = scene.queued("shift-f");
        scene.stroke("shift-r", mac);
        assert!(scene.desk.controls.is_none() && scene.desk.pinned);
        assert!(!scene.desk.needs_tick());
        scene.stroke("shift-m", mac);
        assert!(!scene.desk.event(&source));
        assert!(!scene.desk.event(&mounted));
        scene.paused_at(0);
        scene.stroke("shift-f", mac);
        scene.paused_at(1000);
        scene.stroke("shift-a", mac);
        scene.paused_at(0);
        scene.stroke("k", mac);
        scene.note("印刷 · Side B");
        scene.edit("press", "印刷 · Side B!");
        scene.note("印刷 · Side B!");
    }
}

#[test]
fn launcher_names_and_field_bindings_leave_text_editing_alone() {
    let mut scene = Scene::open();
    scene.key("3");
    scene.key("k");
    scene.key("shift-m");
    scene.key("l");
    for name in [
        "Seek forward 1 s in Studio",
        "Seek back 1 s in Artwork",
        "Hide / show recorder",
    ] {
        scene.destination(name);
    }
    scene.key("escape");
    let starts = sound::tests::starts(&mut scene.desk.sound);
    scene.key("shift-j");
    scene.key("shift-o");
    assert_eq!(starts(), 1);
    assert!(scene.desk.needs_tick());
    scene.key("shift-n");
    assert!(!scene.desk.needs_tick());
    assert!(!scene.desk.pinned);
    for (key, field) in [("3", "press"), ("6", "log")] {
        scene.key(key);
        let input = scene.input(field);
        assert!(input.focus && input.capture.is_none());
        for (chord, _) in input.keys {
            assert!(chord.secondary, "unexpected editor binding {chord:?}");
            assert!(!matches!(
                chord.key.as_str(),
                "enter"
                    | "space"
                    | "tab"
                    | "left"
                    | "right"
                    | "up"
                    | "down"
                    | "backspace"
                    | "delete"
            ));
            assert!(
                chord.shift || !matches!(chord.key.as_str(), "a" | "c" | "x" | "v" | "z" | "y")
            );
        }
    }
}

#[test]
fn short_split_keeps_both_launcher_columns_and_contextual_hint_in_view() {
    let mut scene = Scene::open();
    scene.send(
        None,
        Data::map([
            ("action", "resize".into()),
            ("width", int(1180)),
            ("height", int(644)),
        ]),
    );
    scene.key("l");
    let text = scene.app.drawn_text(&TextOf::Mod(SHELL.into())).unwrap();
    assert!(text.contains("K to split"));
    scene.key("escape");
    scene.key("k");
    scene.key("l");
    let text = scene.app.drawn_text(&TextOf::Mod(SHELL.into())).unwrap();
    assert!(text.contains("D pick up") && !text.contains("K to split"));

    let Node::Stack(root) = scene.app.shell().view().unwrap() else {
        unreachable!()
    };
    let column_top = |header: &str| {
        let column = root
            .children
            .iter()
            .find_map(|node| {
                let Node::Stack(stack) = node else {
                    return None;
                };
                let Node::Stack(first) = stack.children.first()? else {
                    return None;
                };
                (stack.frame.height.is_none() && first.accessible_name().starts_with(header))
                    .then_some(stack)
            })
            .unwrap();
        let top = column.frame.float.unwrap().top.unwrap();
        let height: f32 = column
            .children
            .iter()
            .map(|row| {
                let Node::Stack(row) = row else {
                    unreachable!()
                };
                row.frame.height.unwrap()
            })
            .sum();
        assert!(top + height + 2. <= (644 - BAR) as f32);
        top
    };
    assert_eq!(column_top("Launch"), column_top("Recorder"));
}

#[test]
fn offline_slot_can_be_removed_from_the_editor() {
    for mac in [true, false] {
        let (mut scene, _) = mounted_playback();
        scene.edit("press", "Keep this draft");
        scene.desk.disconnect_studio().unwrap();
        scene.publish();
        let _blocker = scene.desk.tray.as_ref().unwrap().block_restart().unwrap();
        scene.stroke("shift-r", mac);
        assert!(scene.desk.studio().is_empty() && scene.desk.pinned);
        scene.stroke("shift-o", mac);
        assert!(!scene.desk.pinned && scene.desk.controls.is_none());
        assert!(scene.desk.studio().is_empty() && scene.input("press").focus);
    }
}
