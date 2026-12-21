//! GPUI observations from a headless window and its generated AccessKit tree.

use {
    super::{shared::explorer::parity, track},
    crate::{
        e2e::{Natives, Registry, Root, TestAppContext, Window, open_with_root},
        inspect::Pickable,
    },
    gpui_kit::{
        AppContext as _, KeyDownEvent, Keystroke, component::ActiveTheme as _, point, px, size,
    },
    parity::{Draw, Key, Probe},
    serde_json::Value,
};

impl Probe for Window<'_> {
    const HOST: &'static str = "GPUI";

    fn press(&mut self, key: Key) {
        let name = match key {
            Key::Down => "down",
            Key::Enter => "enter",
            Key::Up => "up",
        };
        self.cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse(name).unwrap(),
            is_held: false,
            prefer_character_input: false,
        });
        self.settle();
    }

    fn observe(&mut self, selected: &str) -> Draw {
        track(self, true);
        let pane = self.bounds("pane");
        let labels = self.cx.read_entity(&self.app, |app, _| {
            let sink = app.inspector.recorded();
            let nodes = sink.borrow();
            nodes
                .iter()
                .filter_map(|node| {
                    let Some(Pickable::Text(text)) = &node.crumb.block else {
                        return None;
                    };
                    if matches!(text.as_str(), "main.rs" | "notes.txt" | "case.rs" | "12 KB") {
                        assert_eq!(node.visible.intersect(&pane), node.bounds);
                        assert!(node.bounds.size.width > px(0.));
                        assert!(node.bounds.size.height > px(0.));
                    }
                    if matches!(text.as_str(), "Project files" | "Fichiers du projet") {
                        assert_eq!(node.bounds, node.visible);
                        assert!(node.visible.size.width > px(0.));
                        assert!(node.visible.size.height > px(0.));
                    }
                    Some(text.to_string())
                })
                .collect()
        });
        track(self, false);
        let (dark, focus_label, row_label) = self.cx.update(|win, cx| {
            assert!(self.app.read(cx).inputs.any_focused(win, cx));
            assert!(win.is_a11y_active());
            let tree: Value = serde_json::from_str(&win.debug_a11y_tree_json().unwrap()).unwrap();
            let focused = tree["gpui_focus"].as_str().expect("AX keyboard focus");
            let field = &tree["nodes"][focused]["aria"];
            assert_eq!(field["role"], "TextInput", "{field}");
            let label = field["label"].as_str().expect("named focused field");
            let mut buttons = tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .map(|node| &node["aria"])
                .filter(|aria| aria["role"] == "Button" && aria["label"] == selected);
            let button = buttons.next().expect("selected file in accessibility tree");
            assert!(buttons.next().is_none());
            assert!(
                button["on_action"]
                    .as_array()
                    .is_some_and(|actions| actions.iter().any(|action| action == "Click"))
            );
            (
                cx.theme().is_dark(),
                label.to_owned(),
                button["label"].as_str().unwrap().to_owned(),
            )
        });
        Draw {
            width: f32::from(pane.size.width),
            dark,
            labels,
            focus_label,
            row_label,
        }
    }
}

fn session(case: parity::Case) {
    let mut cx = TestAppContext::single();
    cx.executor().allow_parking();
    let dir = parity::project();
    let root = dir.path().to_owned();
    let mut ws = crate::capabilities::open_for_window(root.as_path(), false, None);
    case.initialize(&mut ws);
    let mut w = open_with_root(
        &mut cx,
        ws,
        dir,
        Registry::default(),
        Natives::default(),
        Root::new,
    );
    // open_with_root supplies no user/profile settings directory.
    w.app
        .update(w.cx, |app, cx| app.set_appearance(case.appearance(), cx));
    w.cx.update(|win, _| win.activate_window());
    w.cx.simulate_resize(size(px(800.), px(600.)));
    w.cx.simulate_accessibility_activation();
    w.settle();
    let pane = w.bounds("pane");
    w.click_at(point(pane.center().x, pane.top() + px(44.)));
    parity::run(&mut w, &root, case);
}

parity::cases!(session);
