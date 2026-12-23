//! What a `ui.diagram` shows, in words: the app draws it itself, so its
//! shapes are no elements of the view. An agent reads here what the user
//! moved, renamed or drew, and what they have selected.

use crate::{Data, node::View};

/// Most bytes an outline takes: some 200 shapes with their links.
const MOST: usize = 16 * 1024;

/// One line for the diagram, then one per shape and link, bottom shape
/// first; nil for another view, or one without a document of shapes.
pub(super) fn outline(view: &View) -> Option<String> {
    if view.name != "diagram" {
        return None;
    }
    let Some(Data::List(shapes)) = view.props.get("shapes") else {
        return None;
    };
    let links = match view.props.get("links") {
        Some(Data::List(links)) => links.as_slice(),
        _ => &[],
    };
    let selected: Vec<&str> = match view.props.get("selected") {
        Some(Data::List(ids)) => ids.iter().filter_map(Data::as_str).collect(),
        _ => Vec::new(),
    };
    let mut lines = vec![format!(
        "{}: {} shapes, {} links",
        view.id,
        shapes.len(),
        links.len()
    )];
    let mut length = lines[0].len();
    let all = shapes
        .iter()
        .map(|item| shape(item, &selected))
        .chain(links.iter().map(|item| link(item, &selected)));
    for line in all {
        length += line.len() + 1;
        if length > MOST {
            lines.push("…".to_owned());
            break;
        }
        lines.push(line);
    }
    Some(lines.join("\n"))
}

fn words<'d>(item: &'d Data, key: &str) -> Option<&'d str> {
    item.get(key)
        .and_then(Data::as_str)
        .filter(|text| !text.is_empty())
}

/// `cart box "Cart" at 40,70 size 140x64 fill #e2e8f0 layer core selected`
fn shape(item: &Data, selected: &[&str]) -> String {
    let id = words(item, "id").unwrap_or("?");
    let number = |key| item.get(key).and_then(Data::as_f64).unwrap_or_default();
    let mut line = format!("{id} {}", words(item, "kind").unwrap_or("box"));
    if let Some(label) = words(item, "label") {
        line.push_str(&format!(" {label:?}"));
    }
    line.push_str(&format!(
        " at {:.0},{:.0} size {:.0}x{:.0}",
        number("x"),
        number("y"),
        number("w"),
        number("h")
    ));
    for key in ["fill", "layer"] {
        if let Some(value) = words(item, key) {
            line.push_str(&format!(" {key} {value}"));
        }
    }
    mark(line, id, selected)
}

/// `l1 cart -> auth "yes"`
fn link(item: &Data, selected: &[&str]) -> String {
    let id = words(item, "id").unwrap_or("?");
    let mut line = format!(
        "{id} {} -> {}",
        words(item, "from").unwrap_or("?"),
        words(item, "to").unwrap_or("?")
    );
    if let Some(label) = words(item, "label") {
        line.push_str(&format!(" {label:?}"));
    }
    mark(line, id, selected)
}

fn mark(mut line: String, id: &str, selected: &[&str]) -> String {
    if selected.contains(&id) {
        line.push_str(" selected");
    }
    line
}
