//! What a `ui.diagram` shows, in words: the app draws it itself, so its
//! shapes are no elements of the view. An agent reads here what the user
//! moved, renamed or drew, and what they have selected.

use {
    crate::{Data, node::View},
    std::collections::HashSet,
};

/// Most bytes an outline takes: some 200 shapes with their links.
const MOST: usize = 16 * 1024;
/// Bytes kept for the line that counts what was left out.
const LEFT_OUT: usize = 32;

/// One line for the diagram, then one per shape and link, bottom shape
/// first. When they are too many, the selected ones go before the others and
/// the last line counts those left out. Nil for another view, or one without a document of shapes.
pub(super) fn outline(view: &View) -> Option<String> {
    // Excalidraw's page writes its own, which the component hands back.
    if view.name == "excalidraw" {
        return words(&view.props, "outline").map(str::to_owned);
    }
    if view.name != "diagram" {
        return None;
    }
    let shapes = match view.props.get("shapes")? {
        Data::List(shapes) => shapes.as_slice(),
        // An empty table reads as a map: a page with nothing on it yet.
        Data::Map(none) if none.is_empty() => &[],
        _ => return None,
    };
    let links = match view.props.get("links") {
        Some(Data::List(links)) => links.as_slice(),
        _ => &[],
    };
    let selected: HashSet<&str> = match view.props.get("selected") {
        Some(Data::List(ids)) => ids.iter().filter_map(Data::as_str).collect(),
        _ => HashSet::new(),
    };
    let mut out = format!(
        "{}: {} shapes, {} links",
        view.id,
        shapes.len(),
        links.len()
    );
    let lines: Vec<(bool, String)> = shapes
        .iter()
        .map(|item| (item, shape(item)))
        .chain(links.iter().map(|item| (item, link(item))))
        .map(|(item, line)| {
            let picked = words(item, "id").is_some_and(|id| selected.contains(id));
            (
                picked,
                if picked {
                    line + " selected"
                } else {
                    line
                },
            )
        })
        .collect();
    let mut room = MOST.saturating_sub(out.len() + LEFT_OUT);
    let mut kept = vec![false; lines.len()];
    for pass in [true, false] {
        for (kept, (picked, line)) in kept.iter_mut().zip(&lines) {
            if *picked != pass {
                continue;
            }
            let Some(left) = room.checked_sub(line.len() + 1) else {
                // In order up to here, rather than whichever still fit.
                room = 0;
                break;
            };
            room = left;
            *kept = true;
        }
    }
    for (_, (_, line)) in kept.iter().zip(&lines).filter(|(kept, _)| **kept) {
        out.push('\n');
        out.push_str(line);
    }
    let left = kept.iter().filter(|kept| !**kept).count();
    if left > 0 {
        out.push_str(&format!("\n… {left} more"));
    }
    Some(out)
}

fn words<'d>(item: &'d Data, key: &str) -> Option<&'d str> {
    item.get(key)
        .and_then(Data::as_str)
        .filter(|text| !text.is_empty())
}

/// `cart box "Cart" at 40,70 size 140x64 fill #e2e8f0 layer core selected`
fn shape(item: &Data) -> String {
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
    line
}

/// `l1 cart -> auth "yes"`
fn link(item: &Data) -> String {
    let id = words(item, "id").unwrap_or("?");
    let mut line = format!(
        "{id} {} -> {}",
        words(item, "from").unwrap_or("?"),
        words(item, "to").unwrap_or("?")
    );
    if let Some(label) = words(item, "label") {
        line.push_str(&format!(" {label:?}"));
    }
    line
}
