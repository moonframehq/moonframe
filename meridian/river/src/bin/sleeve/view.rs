//! Small renderer boundary. Only expose controls drawn by this VM.
use super::Result;
use moonframe_core::{Action, Data, Input, Node, SHELL, Workspace};
use serde_json::{Value, json};
use std::path::Path;

pub struct App(Workspace);

impl App {
    pub fn open(root: &Path, role: &str) -> Result<Self> {
        let app = Self(Workspace::open(
            root.join("apps").join(role).as_path(),
            true,
        ));
        app.nodes()?;
        Ok(app)
    }

    fn nodes(&self) -> Result<&[Node]> {
        let shell = self.0.shell();
        if shell.error().is_some() || !shell.broken().is_empty() {
            return Err(format!("{:?} {:?}", shell.error(), shell.broken()).into());
        }
        let Some(Node::Panel(panel)) = shell.view() else {
            return Err("expected app panel".into());
        };
        Ok(&panel.children)
    }

    pub fn view(&self) -> Result<Value> {
        let mut text = Vec::new();
        let mut buttons = serde_json::Map::new();
        let mut note = None;
        for node in self.nodes()? {
            match node {
                Node::Button(b) if !b.disabled => {
                    if let Some(Action::Send {
                        to: None,
                        msg: Data::String(key),
                    }) = &b.action
                    {
                        buttons.insert(key.clone(), json!(b.label));
                    }
                },
                Node::Text(t) => text.push(&t.text),
                Node::Input(i) => note = i.value.as_deref(),
                _ => return Err("unsupported sleeve node".into()),
            }
        }
        Ok(json!({"text":text,"buttons":buttons,"note":note}))
    }

    pub fn dispatch(&mut self, key: &str, value: &str) -> Result<bool> {
        let action = self.nodes()?.iter().find_map(|node| match node {
            Node::Button(b) if !b.disabled => b
                .action
                .clone()
                .filter(|a| matches!(a, Action::Send {to: None,msg} if msg.as_str()==Some(key))),
            Node::Input(i) if key == "edit" && !i.disabled && value.len() <= 1024 => {
                Some(Action::Send {
                    to: i.to.clone(),
                    msg: Input::message(i.change.as_ref()?, value),
                })
            },
            _ => None,
        });
        if let Some(action) = action {
            self.0.dispatch(SHELL, &action);
            return Ok(true);
        }
        Ok(false)
    }

    pub fn update(&mut self, msg: Data) {
        self.0.send("host", SHELL, msg);
    }
}

#[test]
fn independent_views() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut art = App::open(root, "artwork")?;
    let mut studio = App::open(root, "studio")?;
    assert!(studio.dispatch("choose", "")?);
    assert!(studio.view()?["buttons"]["cancel"].is_string());
    assert!(!art.dispatch("choose", "")?);
    for key in ["preview", "approve", "edit", "undo"] {
        assert!(art.dispatch(key, "on the shore")?);
    }
    assert_eq!(art.view()?["note"], "on the shore");
    assert_eq!(art.view()?["text"][2], "original");
    Ok(())
}
