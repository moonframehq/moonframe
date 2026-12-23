//! Index only the requested targets. Paths are local to one checked tree
//! and discarded before returning. No lookup by line, label or position.
use {
    super::{Conflict, Key, Overrides, Property, Status, Value},
    crate::{Direction, Node, Part, Rules, SemanticAction, Stack, Stylesheet},
    std::collections::HashMap,
};

type Location = Result<Vec<usize>, Conflict>;
type Index<'a> = HashMap<&'a SemanticAction, Location>;

fn scan(node: &Node, path: &mut Vec<usize>, index: &mut Index<'_>) -> Status {
    if let Some(target) = node.semantic_action()
        && let Some(place) = index.get_mut(target)
    {
        *place = match place {
            Err(Conflict::Missing) => Ok(path.clone()),
            _ => Err(Conflict::Ambiguous),
        };
    }
    let mut visit = |i, child: &Node| {
        path.push(i);
        let result = scan(child, path, index);
        path.pop();
        result
    };
    match node {
        Node::Stack(stack) => {
            for (i, child) in stack.children.iter().enumerate() {
                visit(i, child)?;
            }
        },
        Node::Panel(panel) => {
            for (i, child) in panel.actions.iter().chain(&panel.children).enumerate() {
                visit(i, child)?;
            }
        },
        // A list can change without a full draw. Never infer uniqueness
        // across a partial window or an unsupported container.
        Node::List(_) | Node::Split(_) | Node::Overlay(_) | Node::Popover(_) => {
            return Err(Conflict::Unsupported);
        },
        Node::Image(image) if !image.overlay.is_empty() => return Err(Conflict::Unsupported),
        _ => {},
    }
    Ok(())
}

fn at<'a>(mut node: &'a Node, path: &[usize]) -> Result<&'a Stack, Conflict> {
    for &i in path {
        node = match node {
            Node::Stack(s) => s.children.get(i),
            Node::Panel(p) => p.actions.iter().chain(&p.children).nth(i),
            _ => None,
        }
        .ok_or(Conflict::Unsupported)?;
    }
    match node {
        Node::Stack(s) => Ok(s),
        _ => Err(Conflict::Unsupported),
    }
}

fn label(stack: &Stack) -> Result<usize, Conflict> {
    let mut labels = stack
        .children
        .iter()
        .enumerate()
        .filter(|(_, child)| matches!(child, Node::Text(_)));
    let (i, _) = labels.next().ok_or(Conflict::Unsupported)?;
    if labels.next().is_some() {
        return Err(Conflict::Ambiguous);
    }
    Ok(i)
}

fn read(
    stack: &Stack,
    property: Property,
    sheet: &Stylesheet,
    rules: &Rules,
) -> Result<Value, Conflict> {
    match property {
        Property::LabelWeight => {
            let Node::Text(text) = &stack.children[label(stack)?] else {
                return Err(Conflict::Unsupported);
            };
            text.weight.map(Value::Weight).ok_or(Conflict::Unsupported)
        },
        Property::Padding => stack
            .frame
            .padding
            .map(Value::Padding)
            .ok_or(Conflict::Unsupported),
        Property::Gap => {
            if let Some(gap) = stack.frame.gap {
                return Ok(Value::Gap(gap));
            }
            let part = match stack.direction {
                Direction::Row => Part::Row,
                Direction::Column => Part::Column,
            };
            let gap = sheet
                .resolve(part, &stack.look, stack.selected, rules)
                .base
                .gap
                .ok_or(Conflict::Unsupported)?;
            let pixels = gap as u16;
            if f32::from(pixels) != gap {
                return Err(Conflict::Unsupported);
            }
            Ok(Value::StyleGap(pixels))
        },
    }
}

fn write(mut node: &mut Node, path: &[usize], value: Value) -> Status {
    for &i in path {
        node = match node {
            Node::Stack(s) => s.children.get_mut(i),
            Node::Panel(p) => p.actions.iter_mut().chain(&mut p.children).nth(i),
            _ => None,
        }
        .ok_or(Conflict::Unsupported)?;
    }
    let Node::Stack(stack) = node else {
        return Err(Conflict::Unsupported);
    };
    match value {
        Value::Padding(space) => stack.frame.padding = Some(space),
        Value::Gap(space) => stack.frame.gap = Some(space),
        Value::StyleGap(_) => stack.frame.gap = None,
        Value::Weight(weight) => {
            let i = label(stack)?;
            let Node::Text(text) = &mut stack.children[i] else {
                return Err(Conflict::Unsupported);
            };
            text.weight = Some(weight);
        },
    }
    Ok(())
}

pub(super) fn baseline(
    view: &Node,
    key: &Key,
    sheet: &Stylesheet,
    rules: &Rules,
) -> Result<Value, Conflict> {
    let mut index = HashMap::from([(&key.target, Err(Conflict::Missing))]);
    scan(view, &mut Vec::new(), &mut index)?;
    let path = index.remove(&key.target).ok_or(Conflict::Missing)??;
    read(at(view, &path)?, key.property, sheet, rules)
}

impl Overrides {
    fn locations(&self, view: &Node) -> Vec<Location> {
        let mut index: Index<'_> = self
            .0
            .iter()
            .map(|(c, _)| (&c.key.target, Err(Conflict::Missing)))
            .collect();
        let result = scan(view, &mut Vec::new(), &mut index);
        self.0
            .iter()
            .map(|(c, _)| result.and_then(|()| index[&c.key.target].clone()))
            .collect()
    }

    pub(super) fn apply(&mut self, view: &mut Node, sheet: &Stylesheet, rules: &Rules) {
        let paths = self.locations(view);
        for ((change, status), path) in self.0.iter_mut().zip(paths) {
            *status = path.and_then(|path| {
                let current = read(at(view, &path)?, change.key.property, sheet, rules)?;
                if current != change.expected {
                    return Err(Conflict::Changed(current));
                }
                write(view, &path, change.desired)
            });
        }
    }

    pub(super) fn restore(&self, view: &mut Node) {
        // Only full draws may replace supported trees. A successful
        // override still has exactly the shape checked by apply.
        if !self.0.iter().any(|(_, status)| status.is_ok()) {
            return;
        }
        for ((change, status), path) in self.0.iter().zip(self.locations(view)) {
            if status.is_ok()
                && let Ok(path) = path
            {
                let result = write(view, &path, change.expected);
                debug_assert!(result.is_ok());
            }
        }
    }
}
