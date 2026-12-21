//! Project the trusted panel and dispatch only actions present in that panel.
use {
    super::{Rows, valid_rows},
    moonframe_core::{Action, Data, Input, Node, SHELL, Workspace},
    serde_json::{Value, json},
    std::path::Path,
};

pub(super) struct App(Workspace);

pub(super) struct View {
    pub rows: Rows,
    title: String,
    summary: String,
    add: bool,
    clear: bool,
}

impl View {
    pub fn reply(&self, revision: u64, error: &str) -> Value {
        let rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, (label, done))| json!({"label": label, "done": done, "action": toggle(i)}))
            .collect();
        json!({
            "revision": revision, "title": self.title, "summary": self.summary,
            "rows": rows, "add": self.add, "clear": self.clear, "error": error,
        })
    }
}

fn toggle(index: usize) -> String {
    format!("toggle:{}", index + 1)
}

fn button(node: &Node) -> Option<(&str, &Action, &Data, bool)> {
    let Node::Button(b) = node else {
        return None;
    };
    let action = b.action.as_ref()?;
    let Action::Send { to: None, msg } = action else {
        return None;
    };
    Some((msg.get("action")?.as_str()?, action, msg, !b.disabled))
}

impl App {
    pub fn open(root: &Path) -> Self {
        Self(Workspace::open(root, true))
    }

    pub fn restore(&mut self, rows: &[(String, bool)]) -> Option<View> {
        let items = rows
            .iter()
            .map(|(label, done)| {
                Data::map([
                    ("label", Data::String(label.clone())),
                    ("done", Data::Bool(*done)),
                ])
            })
            .collect();
        self.0
            .send("host", SHELL, Data::map([("restore", Data::List(items))]));
        self.view().filter(|view| view.rows == rows)
    }

    fn panel(&self) -> Option<&moonframe_core::Panel> {
        let shell = self.0.shell();
        if shell.error().is_some() || !shell.broken().is_empty() {
            return None;
        }
        let Node::Panel(panel) = shell.view()? else {
            return None;
        };
        Some(panel)
    }

    fn view(&self) -> Option<View> {
        let panel = self.panel()?;
        let [
            Node::Text(summary),
            Node::Input(input),
            add,
            Node::Stack(buttons),
            clear,
        ] = panel.children.as_slice()
        else {
            return None;
        };
        let ("add", _, _, add) = button(add)? else {
            return None;
        };
        let ("clear", _, _, clear) = button(clear)? else {
            return None;
        };
        let mut rows = Vec::new();
        for node in &buttons.children {
            let Node::Button(row) = node else {
                return None;
            };
            let (key, _, msg, true) = button(node)? else {
                return None;
            };
            let Data::Bool(done) = msg.get("done")? else {
                return None;
            };
            if key != toggle(rows.len()) {
                return None;
            }
            rows.push((row.label.clone(), *done));
        }
        let title = panel.title.as_ref()?;
        if title != "Tasks" || summary.text.len() > 128 || !valid_rows(&rows) {
            return None;
        }
        Some(View {
            rows,
            title: title.clone(),
            summary: summary.text.clone(),
            // M11 sends the label with Add and keeps the draft in GTK.
            // An empty controlled entry only disables the M13 button.
            // apply() rechecks the rendered action after setting the label.
            add: !input.disabled && (add || input.value.as_deref() == Some("")),
            clear,
        })
    }

    pub fn apply(&mut self, key: &str, text: Option<&str>) -> Option<View> {
        if let Some(value) = text {
            let edit = self.panel()?.children.iter().find_map(|node| match node {
                Node::Input(i) if !i.disabled && i.to.is_none() => Some(Action::Send {
                    to: None,
                    msg: Input::message(i.change.as_ref()?, value),
                }),
                _ => None,
            })?;
            self.0.dispatch(SHELL, &edit);
        }
        // The input message can change the available buttons.
        let action = self
            .panel()?
            .children
            .iter()
            .flat_map(|node| match node {
                Node::Stack(rows) => rows.children.as_slice(),
                _ => std::slice::from_ref(node),
            })
            .find_map(|node| {
                let (name, action, _, enabled) = button(node)?;
                (enabled && name == key).then(|| action.clone())
            })?;
        self.0.dispatch(SHELL, &action);
        self.view()
    }
}
