//! Rune observations from its headless retained layout and AccessKit tree.

use {
    super::shared::explorer::parity,
    crate::{
        Ui, on_key, poll,
        tests::{click_at, rect_of, settle},
        view,
    },
    parity::{Draw, Probe},
    rune::{
        Env, Key, KeyEvent, Mods, Runtime,
        accesskit::{Action, Role},
    },
};

impl Probe for Runtime<Ui> {
    const HOST: &'static str = "Rune";

    fn press(&mut self, key: parity::Key) {
        self.key(KeyEvent {
            key: match key {
                parity::Key::Down => Key::Down,
                parity::Key::Enter => Key::Enter,
                parity::Key::Up => Key::Up,
            },
            mods: Mods::default(),
        });
        settle(self);
    }

    fn observe(&mut self, selected: &str) -> Draw {
        // A pane resize can still be interpolating after the host’s first
        // settle pass. Advance virtual frames before checking exact bounds.
        settle(self);
        let elements = self.elements();
        // Resolve the left pane through its fixed sibling, independently
        // of the width passed to Luau.
        let sibling = elements
            .iter()
            .find(|el| {
                let [x, _, width, height] = el.rect;
                !el.exiting && x > 0. && width == 320. && height > 100.
            })
            .expect("fixed right column");
        let pane = elements
            .iter()
            .find(|el| {
                !el.exiting && el.parent == sibling.parent && el.rect[0] == 0. && el.rect[3] > 100.
            })
            .expect("allocated Explorer pane");
        let width = pane.rect[2];
        assert_eq!(width, pane.target[2]);
        assert_eq!(width, sibling.rect[0]);
        let mut fields = elements
            .iter()
            .filter(|el| el.role == "textbox" && el.focused && !el.exiting);
        let field = fields.next().expect("keyboard focus in filter");
        assert!(fields.next().is_none());
        assert!(field.visible[2] > 0. && field.visible[3] > 0.);
        assert!(field.visible[0] + field.visible[2] <= width);

        let labels = elements
            .iter()
            .filter(|el| !el.exiting)
            .filter_map(|el| {
                let text = el.text.as_deref()?;
                if matches!(
                    text,
                    "main.rs"
                        | "notes.txt"
                        | "case.rs"
                        | "12 KB"
                        | "Project files"
                        | "Fichiers du projet"
                ) {
                    assert!(el.opacity > 0.);
                    assert_eq!(el.rect, el.visible);
                    assert!(el.visible[2] > 0. && el.visible[3] > 0.);
                    if !matches!(text, "Project files" | "Fichiers du projet") {
                        assert!(el.visible[0] + el.visible[2] <= width);
                    }
                }
                Some(text.to_owned())
            })
            .collect();
        let tree = self.accessibility_tree();
        let (_, focused) = tree
            .nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .expect("AX focus in current tree");
        assert_eq!(focused.role(), Role::TextInput);
        let mut buttons = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Button && node.label() == Some(selected));
        let (_, button) = buttons.next().expect("selected file in accessibility tree");
        assert!(buttons.next().is_none());
        assert!(button.supports_action(Action::Click));
        assert!(!button.is_disabled());
        Draw {
            width,
            dark: self.state.dark,
            labels,
            focus_label: focused.label().expect("named focused field").to_owned(),
            row_label: button.label().unwrap().to_owned(),
        }
    }
}

fn session(case: parity::Case) {
    let dir = parity::project();
    let mut ui = Ui::open(dir.path().to_owned(), None);
    case.initialize(&mut ui.workspace_mut());
    ui.show_appearance(case.appearance());
    let mut window = Runtime::new(ui, view, (800., 600.), Env::new(case.dark, 1.));
    window.poll = Some(poll);
    window.on_key = Some(on_key);
    settle(&mut window);
    let field = rect_of(&window, |el| el.role == "textbox" && !el.exiting);
    click_at(&mut window, field);
    parity::run(&mut window, dir.path(), case);
}

parity::cases!(session);
