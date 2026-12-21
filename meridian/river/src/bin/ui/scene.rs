//! Project the entire panel and its private routes together or reject both.
use {
    super::{ERROR, OUTPUT, single_line, valid_value},
    moonframe_core::{Action, Data, Direction, Extras, Input, Look, Node, Workspace},
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        io::{self, Write},
    },
};

enum Route {
    // keep-sorted start
    Change(Data),
    Click(Data),
    Disabled,
    // keep-sorted end
}

pub(super) struct Scene {
    routes: HashMap<String, Route>,
    success: Vec<u8>,
    rejected: Vec<u8>,
}

impl Scene {
    pub(super) fn project(app: &Workspace, revision: u64) -> Option<Self> {
        let shell = app.shell();
        if shell.error().is_some() || !shell.broken().is_empty() {
            return None;
        }
        let Node::Panel(panel) = shell.view()? else {
            return None;
        };
        let title = panel.title.as_deref()?;
        if !panel.actions.is_empty() || title.trim().is_empty() || !single_line(title) {
            return None;
        }
        style(&panel.look)?;
        let mut builder = Builder {
            routes: HashMap::new(),
            remaining: 128,
            bytes: OUTPUT.checked_sub(title.len())?,
        };
        let mut frame = json!({"title":title, "revision":revision, "error":""});
        frame["children"] = builder.children(&panel.children, "", 1)?;
        // Both forms must fit before the renderer can see this revision.
        let success = encode(&frame)?;
        frame["error"] = Value::from(ERROR);
        let rejected = encode(&frame)?;
        Some(Self {
            routes: builder.routes,
            success,
            rejected,
        })
    }

    pub(super) fn reply(&self, out: &mut impl Write, accepted: bool) -> io::Result<()> {
        let bytes = if accepted {
            &self.success
        } else {
            &self.rejected
        };
        out.write_all(bytes)?;
        out.flush()
    }

    pub(super) fn action(&self, target: &str, value: Option<&str>) -> Option<Action> {
        let msg = match (self.routes.get(target)?, value) {
            (Route::Click(msg), None) => msg.clone(),
            (Route::Change(msg), Some(value)) => Input::message(msg, value),
            _ => return None,
        };
        Some(Action::Send { to: None, msg })
    }
}

fn encode(frame: &Value) -> Option<Vec<u8>> {
    let mut bytes = serde_json::to_vec(frame).ok()?;
    bytes.push(b'\n');
    (bytes.len() <= OUTPUT).then_some(bytes)
}

fn style(look: &Look) -> Option<&str> {
    match look.class.as_slice() {
        [] => Some(""),
        [name] => match name.as_str() {
            "eyebrow" | "muted" | "result" | "card" | "primary" | "danger" | "accent" => Some(name),
            _ => None,
        },
        _ => None,
    }
}

fn passive(extras: &Extras) -> bool {
    extras.context.is_none() && extras.copy.is_none() && !extras.held
}

struct Builder {
    routes: HashMap<String, Route>,
    remaining: usize,
    bytes: usize,
}

impl Builder {
    // Bound the raw strings before copying them into JSON. Encoding checks
    // exact wire size, including escaping, structure and the final LF.
    fn text<'a>(&mut self, text: &'a str) -> Option<&'a str> {
        self.bytes = self.bytes.checked_sub(text.len())?;
        (!text.contains('\0')).then_some(text)
    }

    fn children(&mut self, nodes: &[Node], parent: &str, depth: usize) -> Option<Value> {
        if depth > 8 && !nodes.is_empty() {
            return None;
        }
        self.remaining = self.remaining.checked_sub(nodes.len())?;
        let mut children = Vec::with_capacity(nodes.len());
        for (index, node) in nodes.iter().enumerate() {
            let path = format!("{parent}/{index}");
            children.push(self.node(node, &path, depth)?);
        }
        Some(Value::Array(children))
    }

    fn route(&mut self, target: &str, disabled: bool, route: Route) -> Option<()> {
        let route = if disabled {
            Route::Disabled
        } else {
            route
        };
        if target.len() > 128 || self.routes.insert(target.to_owned(), route).is_some() {
            return None;
        }
        Some(())
    }

    fn node(&mut self, node: &Node, path: &str, depth: usize) -> Option<Value> {
        match node {
            Node::Stack(stack) => {
                if stack.action.is_some()
                    || stack.measure.is_some()
                    || stack.outside.is_some()
                    || !stack.keys.is_empty()
                    || stack.pointer.is_some()
                    || stack.ends.is_some()
                    || stack.drag
                    || !passive(&stack.extras)
                {
                    return None;
                }
                let kind = match stack.direction {
                    Direction::Row => "row",
                    Direction::Column => "column",
                };
                let mut row = json!({"kind":kind, "style":style(&stack.look)?});
                row["children"] = self.children(&stack.children, path, depth + 1)?;
                Some(row)
            },
            Node::Text(t) if passive(&t.extras) => Some(json!({
                "kind":"text", "style":style(&t.look)?, "text":self.text(&t.text)?,
            })),
            Node::Divider => Some(json!({"kind":"divider", "style":""})),
            Node::Button(b) if b.icon.is_none() && passive(&b.extras) => {
                let Action::Send {
                    to: None,
                    msg: msg @ Data::String(_),
                } = b.action.as_ref()?
                else {
                    return None;
                };
                if b.label.trim().is_empty() {
                    return None;
                }
                let target = format!("button{path}");
                self.route(&target, b.disabled, Route::Click(msg.clone()))?;
                Some(json!({
                    "kind":"button", "style":style(&b.look)?, "label":self.text(&b.label)?,
                    "disabled":b.disabled, "target":target,
                }))
            },
            Node::Input(input) => self.input(input),
            _ => None,
        }
    }

    fn input(&mut self, input: &Input) -> Option<Value> {
        let id = input.id.as_deref()?;
        let value = input.value.as_deref()?;
        let change @ Data::String(_) = input.change.as_ref()? else {
            return None;
        };
        if id.len() > 128
            || id.trim().is_empty()
            || !single_line(id)
            || !valid_value(value)
            || input.to.is_some()
            || input.multiline
            || input.secret
            || input.browser.is_some()
            || input.capture.is_some()
            || input.submit.is_some()
            || input.select.is_some()
            || input.blur.is_some()
            || input.paste.is_some()
            || !input.keys.is_empty()
            || !input.history.is_empty()
            || input.placeholders
            || input.caret.is_some()
            || !input.marks.is_empty()
        {
            return None;
        }
        let target = format!("input:{id}");
        self.route(&target, input.disabled, Route::Change(change.clone()))?;
        let placeholder = self.text(input.placeholder.as_deref().unwrap_or(""))?;
        Some(json!({
            "kind":"input", "style":style(&input.look)?, "value":self.text(value)?,
            "placeholder":placeholder, "disabled":input.disabled, "focus":input.focus,
            "target":target,
        }))
    }
}
