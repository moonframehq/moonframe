//! The element an act is for: what doing it sends, the node that takes it, so
//! the host can show where that is, and what to ask the user before.

use {
    super::{
        Acting, Flow, Reading, ViewAct, Visited, action, click, copied, disabled_control, fill,
        parse_reference, spare,
    },
    crate::{
        Action, AgentView, Asks, Data, Input, List, Node, Workspace, workspace::agents::yes_says,
    },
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
    /// What the button that agrees says: what the control that asks does.
    pub yes: Option<String>,
}

/// An element pointed at, for as long as its reference means the same one.
#[derive(Clone, Debug)]
pub struct NamedSpot<'w> {
    /// The very node that is drawn.
    pub node: &'w Node,
    pub name: String,
    /// The lists it is in, which only build the rows that show.
    pub lists: Vec<&'w List>,
}

/// Longest name of a control in the question before an agent uses it.
const MAX_ASKED: usize = 80;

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
        let (asks, yes) = self
            .asked_before(name, reaches, &chain, act, &acting)
            .or_else(|| Some((self.asked_anyway(&reading, &chain, act, &acting)?, None)))
            .unzip();
        Ok(ViewTarget {
            node,
            root: root.node,
            asks,
            yes: yes.flatten(),
            acting,
        })
    }

    /// [`Self::view_target`] for an agent: refused in a view it only points
    /// at.
    pub fn agent_target<'w>(
        &'w self,
        name: &'w str,
        reaches: &dyn Fn(&str) -> bool,
        reference: &str,
        act: &ViewAct,
    ) -> Result<ViewTarget<'w>, String> {
        if self.view_access(name) == Some(AgentView::Point) {
            return Err(
                "only the user does that here: `point` at it, and say what to press".to_owned(),
            );
        }
        self.view_target(name, reaches, reference, act)
    }

    /// The element `reference` of the mod `name`'s view, for an agent to
    /// point at, and the whole of that view. Nothing is sent.
    pub fn view_spot<'w>(
        &'w self,
        name: &'w str,
        reaches: &dyn Fn(&str) -> bool,
        reference: &str,
    ) -> Result<(&'w Node, &'w Node), String> {
        let reading = Reading::new(reaches);
        let root = self.view_root(name, &reading)?;
        let (at, _) = self.referred(&reading, root, name, reference)?;
        Ok((at.node, root.node))
    }

    /// The element [`Self::view_spot`] finds, with what it is called, to tell
    /// whether a reference still means the same one.
    pub fn named_spot<'w>(
        &'w self,
        name: &'w str,
        reaches: &dyn Fn(&str) -> bool,
        reference: &str,
    ) -> Result<NamedSpot<'w>, String> {
        let reading = Reading::new(reaches);
        let root = self.view_root(name, &reading)?;
        let (at, around) = self.referred(&reading, root, name, reference)?;
        let lists = around.iter().filter_map(|outer| match outer.node {
            Node::List(list) => Some(list),
            _ => None,
        });
        Ok(NamedSpot {
            node: at.node,
            name: self.name(&reading, at),
            lists: lists.collect(),
        })
    }

    /// The question before any act on a view whose mod has the user asked
    /// first, but a click on a control that says `asks = false`. A key goes
    /// where the view sends it, so one always asks.
    fn asked_anyway(
        &self,
        reading: &Reading<'_>,
        chain: &[Visited<'_>],
        act: &ViewAct,
        acting: &Acting,
    ) -> Option<String> {
        let (Acting::Send { owner, .. }
        | Acting::Fill { owner, .. }
        | Acting::Copy { owner, .. }
        | Acting::FieldKey { owner, .. }) = acting;
        if !self.asks_first(owner) {
            return None;
        }
        let clicked = chain
            .iter()
            .find(|at| action(at.node).is_some() || copied(at.node).is_some());
        let clicks = matches!(act, ViewAct::Click | ViewAct::Select(_));
        if clicks && clicked.is_some_and(|at| asks(at.node) == Some(&Asks::Never)) {
            return None;
        }
        let at = if clicks {
            clicked
        } else {
            chain.first()
        };
        let name = at.map(|at| self.name(reading, *at)).unwrap_or_default();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let name = super::cut(&name, MAX_ASKED);
        let what = if name.is_empty() {
            "something with no name".to_owned()
        } else {
            format!("\u{201c}{name}\u{201d}")
        };
        Some(match act {
            ViewAct::Click | ViewAct::Select(_) => format!("Let the agent click {what}?"),
            ViewAct::Fill(_) => format!("Let the agent type in {what}?"),
            ViewAct::Press(key) => format!("Let the agent press {key} on {what}?"),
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
    /// a key or a menu that does the same as its click asks the same. With
    /// it, what a button that asks says.
    fn asked_before(
        &self,
        name: &str,
        reaches: &dyn Fn(&str) -> bool,
        chain: &[Visited<'_>],
        act: &ViewAct,
        acting: &Acting,
    ) -> Option<(String, Option<String>)> {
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
        let same = |at: &Visited<'_>| {
            let does = action(at.node).zip(sends.as_ref());
            does.is_some_and(|(does, sends)| self.does_same((at.owner, does), (from, sends), field))
                || (copies.is_some() && copied(at.node) == copies)
        };
        let asked = |at: &Visited<'_>| {
            let Some(Asks::First(question)) = asks(at.node).filter(|_| same(at)) else {
                return None;
            };
            let yes = match at.node {
                Node::Button(button) => yes_says(at.owner, &button.label),
                Node::Item(item) => yes_says(at.owner, &item.label),
                _ => None,
            };
            Some((question.clone(), yes))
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
                ViewAct::Press(key) => (format!("Press {key} here?"), None),
                _ => ("Let the agent do this?".to_owned(), None),
            })
        })
    }

    /// Whether what a control `does` and what an act `sends`, each from the
    /// mod that drew it, come to the same: a mod may be named, or be the
    /// `parent`, or go without saying.
    fn does_same(
        &self,
        (owner, does): (&str, &Action),
        (from, sends): (&str, &Action),
        field: bool,
    ) -> bool {
        let reached = |from: &str, to: &Option<String>| {
            to.as_deref()
                .map_or_else(|| from.to_owned(), |to| self.resolve(from, to))
        };
        match (does, sends) {
            (
                Action::Send { to, msg },
                Action::Send {
                    to: other,
                    msg: sent,
                },
            ) => {
                (msg == sent || (field && says(msg, sent)))
                    && reached(owner, to) == reached(from, other)
            },
            (
                Action::Browser { to, id, command },
                Action::Browser {
                    to: other,
                    id: at,
                    command: sent,
                },
            ) => (id, command) == (at, sent) && reached(owner, to) == reached(from, other),
            _ => does == sends,
        }
    }
}

/// Whether the control that sends `msg` sends what a field makes of `sent`,
/// whatever it holds: only the host knows that, and it may change by then.
fn says(msg: &Data, sent: &Data) -> bool {
    let bare = |msg: &Data| match msg {
        Data::Map(entries) => {
            let mut entries = entries.clone();
            entries.remove("value");
            entries.remove("caret");
            Some(entries)
        },
        _ => None,
    };
    bare(msg).is_some_and(|msg| Some(msg) == bare(&Input::message(sent, "")))
}

fn asks(node: &Node) -> Option<&Asks> {
    match node {
        Node::Button(button) => Some(&button.extras.asks),
        Node::Item(item) => Some(&item.extras.asks),
        Node::Stack(stack) => Some(&stack.extras.asks),
        _ => None,
    }
}
