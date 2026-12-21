//! Project the entire panel and its private routes together or reject both.
#[cfg(test)]
mod tests;

use {
    super::{ERROR, OUTPUT, single_line, valid_value},
    moonframe_core::{Action, Button, Data, Direction, Extras, Input, Look, Node, Workspace},
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        io::{self, Write},
    },
};

const MAX_TARGET: usize = 128;

enum Route {
    // keep-sorted start
    Click(Data),
    Disabled,
    Input { change: Data, submit: Option<Data> },
    // keep-sorted end
}

pub(super) struct Scene {
    routes: HashMap<String, Route>,
    success: Vec<u8>,
    rejected: Vec<u8>,
}

impl Scene {
    pub(super) fn project(app: &Workspace, revision: u64) -> Option<Self> {
        Self::with_state(app, revision, None)
    }

    pub(super) fn with_state(app: &Workspace, revision: u64, state: Option<&str>) -> Option<Self> {
        Self::build(app, revision, state, false)
    }

    pub(super) fn build(
        app: &Workspace,
        revision: u64,
        state: Option<&str>,
        tally: bool,
    ) -> Option<Self> {
        if !matches!(state, None | Some("restored" | "saved" | "unavailable")) {
            return None;
        }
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
            read_only: state == Some("unavailable"),
            tally,
            remaining: 128,
            bytes: OUTPUT.checked_sub(title.len())?,
        };
        let mut frame = json!({"title":title, "revision":revision, "error":ERROR});
        frame["children"] = builder.children(&panel.children, "", 1)?;
        // Replaying a rejection must never replay a save or restore marker.
        let rejected = encode(&frame)?;
        frame["error"] = Value::from("");
        if let Some(state) = state {
            frame["state"] = Value::from(state);
        }
        let success = encode(&frame)?;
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

    pub(super) fn disabled(&self, target: &str) -> bool {
        matches!(self.routes.get(target), Some(Route::Disabled))
    }

    pub(super) fn action(&self, target: &str, value: Option<&str>) -> Option<Action> {
        let msg = match (self.routes.get(target)?, value) {
            (Route::Click(msg), None) => msg.clone(),
            (Route::Input { change, .. }, Some(value)) => Input::message(change, value),
            _ => return None,
        };
        Some(Action::Send { to: None, msg })
    }

    pub(super) fn submit(&self, target: &str) -> Option<Action> {
        let Route::Input {
            submit: Some(msg), ..
        } = self.routes.get(target)?
        else {
            return None;
        };
        // Earlier change events already delivered the controlled draft.
        Some(Action::Send {
            to: None,
            msg: msg.clone(),
        })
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

pub(super) fn tally_step(msg: &Data) -> bool {
    matches!(msg, Data::String(name) if matches!(name.as_str(), "add" | "subtract"))
}

fn passive(extras: &Extras) -> bool {
    extras.context.is_none() && extras.copy.is_none() && !extras.held
}

struct Builder {
    routes: HashMap<String, Route>,
    read_only: bool,
    tally: bool,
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
        if target.len() > MAX_TARGET || self.routes.insert(target.to_owned(), route).is_some() {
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
            Node::Button(b) if b.icon.is_none() && passive(&b.extras) => self.button(b, path),
            Node::Input(input) => self.input(input),
            _ => None,
        }
    }

    fn button(&mut self, button: &Button, path: &str) -> Option<Value> {
        let Action::Send { to: None, msg } = button.action.as_ref()? else {
            return None;
        };
        let label = self.text(&button.label)?;
        if label.trim().is_empty() {
            return None;
        }
        let disabled = button.disabled || self.read_only;
        if matches!(button.look.class.as_slice(), [class] if class == "check") {
            // The action can change when a previous row goes away. Only the
            // stable ID identifies the widget across revisions.
            action_fields(msg, 3)?;
            let checked = msg.get("done")?.as_bool()?;
            let target = target("check:", msg.get("id")?.as_str()?)?;
            self.route(&target, disabled, Route::Click(msg.clone()))?;
            return Some(json!({
                "kind":"checkbox", "style":"", "label":label, "checked":checked,
                "disabled":disabled, "target":target,
            }));
        }
        if let Data::String(_) = msg {
            message(msg)?;
        } else {
            action_fields(msg, 1)?;
        }
        let target = format!("button{path}");
        self.route(&target, disabled, Route::Click(msg.clone()))?;
        let mut node = json!({
            "kind":"button", "style":style(&button.look)?, "label":label,
            "disabled":disabled, "target":target,
        });
        if self.tally && !disabled && tally_step(msg) {
            node["repeatable"] = Value::Bool(true);
        }
        Some(node)
    }

    fn input(&mut self, input: &Input) -> Option<Value> {
        let id = input.id.as_deref()?;
        if id.trim().is_empty() || !single_line(id) || id.len() > MAX_TARGET - "input:".len() {
            return None;
        }
        let target = format!("input:{id}");
        let value = input.value.as_deref()?;
        let change = message(input.change.as_ref()?)?;
        if let Some(submit) = &input.submit {
            message(submit)?;
        }
        if !valid_value(value)
            || input.to.is_some()
            || input.multiline
            || input.secret
            || input.browser.is_some()
            || input.capture.is_some()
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
        let disabled = input.disabled || self.read_only;
        self.route(
            &target,
            disabled,
            Route::Input {
                change: change.clone(),
                submit: input.submit.clone(),
            },
        )?;
        let placeholder = self.text(input.placeholder.as_deref().unwrap_or(""))?;
        let mut node = json!({
            "kind":"input", "style":style(&input.look)?, "value":self.text(value)?,
            "placeholder":placeholder, "disabled":disabled, "focus":input.focus,
            "target":target,
        });
        if !disabled && input.submit.is_some() {
            node["submit"] = Value::Bool(true);
        }
        Some(node)
    }
}

fn target(prefix: &str, id: &str) -> Option<String> {
    if id.len() > MAX_TARGET.checked_sub(prefix.len())?
        || id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return None;
    }
    Some(format!("{prefix}{id}"))
}

fn message(msg: &Data) -> Option<&Data> {
    let name = msg.as_str()?;
    (name.len() <= 128 && !name.trim().is_empty() && single_line(name)).then_some(msg)
}

// Validate the exact flat shape before cloning any app-supplied data.
fn action_fields(msg: &Data, count: usize) -> Option<()> {
    let Data::Map(fields) = msg else {
        return None;
    };
    if fields.len() != count {
        return None;
    }
    message(fields.get("action")?)?;
    Some(())
}
