//! The element an act is for: what doing it sends, the node that takes it, so
//! the host can show where that is, and what to ask the user before.

use {
    super::{
        Acting, Flow, Reading, ViewAct, Visited, action, click, copied, disabled_control, fill,
        parse_reference, spare,
    },
    crate::{Action, Data, Input, Node, Workspace},
};

/// The element an act is for.
#[derive(Clone, Debug)]
pub struct ViewTarget<'w> {
    /// What takes it: the control clicked, the option chosen, the field.
    /// The very node that is drawn, so a host finds it as it draws.
    pub node: &'w Node,
    /// The whole view of the mod that was named.
    pub root: &'w Node,
    pub acting: Acting,
    /// The question (`asks`) the user answers before an agent does this.
    pub asks: Option<String>,
}

impl Workspace {
    /// The element of the mod `name`'s view that doing `act` to `reference`
    /// is for, and what that sends.
    pub fn view_target<'w>(
        &'w self,
        name: &'w str,
        reaches: &dyn Fn(&str) -> bool,
        reference: &str,
        act: &ViewAct,
    ) -> Result<ViewTarget<'w>, String> {
        let reading = Reading::new(reaches);
        let root = self.view_root(name, &reading)?;
        let (at, around) = self.referred(&reading, root, name, reference)?;
        // The element, then those around it, nearest first.
        let mut chain = around;
        chain.push(at);
        chain.reverse();
        let (node, acting) = match act {
            ViewAct::Click => {
                let acting = click(&chain)?;
                let taker = chain.iter().find(|at| super::is_option(at.node));
                (taker.map_or(at.node, |at| at.node), acting)
            },
            ViewAct::Fill(text) => (at.node, fill(at, text)?),
            // Do not turn activation of a disabled row into an enclosing
            // dialog's default action. Other keys, including Escape, bubble.
            ViewAct::Press(key)
                if matches!(key.as_str(), "enter" | "space")
                    && matches!(at.node, Node::Stack(_))
                    && disabled_control(at.node) =>
            {
                return Err("it is disabled".to_owned());
            },
            ViewAct::Press(key) => (at.node, self.press(&reading, &chain, key)?),
            ViewAct::Select(option) => {
                let chosen = self.option(&reading, at, option)?;
                let acting = click(&[chosen])?;
                // Its own question counts first, as a clicked control's does.
                chain.insert(0, chosen);
                (chosen.node, acting)
            },
        };
        Ok(ViewTarget {
            node,
            root: root.node,
            asks: self.asked_before(name, reaches, &chain, act, &acting),
            acting,
        })
    }

    /// The element `reference` of the view `root`, and those around it.
    fn referred<'w>(
        &'w self,
        reading: &Reading<'_>,
        root: Visited<'w>,
        name: &str,
        reference: &str,
    ) -> Result<(Visited<'w>, Vec<Visited<'w>>), String> {
        let named = reference.starts_with('@');
        let wanted = if named {
            Vec::new()
        } else {
            parse_reference(reference)?
        };
        let mut ambiguous = false;
        let mut found = None;
        let (mut path, mut around) = spare();
        self.walk(
            reading,
            root,
            &mut path,
            &mut around,
            &mut |path, at, around| {
                if named {
                    if at.named_ref().as_deref() == Some(reference) {
                        if found.is_some() {
                            ambiguous = true;
                            return Flow::Stop;
                        }
                        found = Some((at, around.to_vec()));
                    }
                    Flow::Into
                } else if path == wanted.as_slice() {
                    found = Some((at, around.to_vec()));
                    Flow::Stop
                } else if wanted.starts_with(path) {
                    Flow::Into
                } else {
                    Flow::Over
                }
            },
        );
        if named && (ambiguous || reading.spent()) {
            return Err("cannot uniquely resolve the named control".to_owned());
        }
        found.ok_or_else(|| {
            format!("no element `{reference}` in `{name}`'s view; read the tree again")
        })
    }

    /// The question of a control in the view that sends or copies what `acting` does:
    /// a key or a menu that does the same as its click asks the same.
    fn asked_before(
        &self,
        name: &str,
        reaches: &dyn Fn(&str) -> bool,
        chain: &[Visited<'_>],
        act: &ViewAct,
        acting: &Acting,
    ) -> Option<String> {
        let (from, copies, sends, field) = match acting {
            Acting::Send { owner, action } => (owner, None, Some(action.clone()), false),
            Acting::Copy { owner, text, then } => (owner, Some(text), then.clone(), false),
            Acting::FieldKey {
                owner,
                to,
                msg: Some(msg),
                ..
            }
            | Acting::Fill {
                owner,
                to,
                change: Some(msg),
                ..
            } => {
                let sends = Action::Send {
                    to: to.clone(),
                    msg: msg.clone(),
                };
                (owner, None, Some(sends), true)
            },
            _ => return None,
        };
        let same = |node: &Node| {
            let does = action(node);
            (sends.is_some() && does == sends.as_ref())
                || (field
                    && does
                        .zip(sends.as_ref())
                        .is_some_and(|(does, sends)| says(does, sends)))
                || (copies.is_some() && copied(node) == copies)
        };
        let asked = |at: &Visited<'_>| {
            asks(at.node)
                .filter(|_| at.owner == from && same(at.node))
                .cloned()
        };
        // The element itself first: the rest of a huge view is not all read.
        if let Some(question) = chain.iter().find_map(asked) {
            return Some(question);
        }
        // The control may be in a menu that is closed now.
        let reading = Reading {
            closed: true,
            ..Reading::new(reaches)
        };
        let root = self.view_root(name, &reading).ok()?;
        let (mut path, mut around) = spare();
        let mut question = None;
        self.walk(&reading, root, &mut path, &mut around, &mut |_, at, _| {
            question = asked(&at);
            if question.is_some() {
                Flow::Stop
            } else {
                Flow::Into
            }
        });
        // Not all was read, so a control that asks may have been missed.
        question.or_else(|| {
            reading.spent().then(|| match act {
                ViewAct::Press(key) => format!("Press {key} here?"),
                _ => "Let the agent do this?".to_owned(),
            })
        })
    }
}

/// Whether the control that `does` sends what a field makes of `sends`,
/// whatever it holds: only the host knows that, and it may change by then.
fn says(does: &Action, sends: &Action) -> bool {
    let (
        Action::Send { to, msg },
        Action::Send {
            to: field,
            msg: sent,
        },
    ) = (does, sends)
    else {
        return false;
    };
    let bare = |msg: &Data| match msg {
        Data::Map(entries) => {
            let mut entries = entries.clone();
            entries.remove("value");
            entries.remove("caret");
            Some(entries)
        },
        _ => None,
    };
    to == field && bare(msg).is_some_and(|msg| Some(msg) == bare(&Input::message(sent, "")))
}

fn asks(node: &Node) -> Option<&String> {
    match node {
        Node::Button(button) => button.extras.asks.as_ref(),
        Node::Item(item) => item.extras.asks.as_ref(),
        Node::Stack(stack) => stack.extras.asks.as_ref(),
        _ => None,
    }
}
