//! What a diagram's items are. A window draws what any chat's agent wrote,
//! so what it could not draw is refused here.
//!
//! - `page` { title }: a tab
//! - `layer` { page, title, hidden? }: bottom first
//! - `shape` { page, kind, x, y, w, h, label?, fill?, layer? }
//! - `link` { page, from, to, label?, dashed? }

use {
    crate::board::{Board, Item, Refused},
    serde_json::Value,
    std::collections::{BTreeMap, BTreeSet},
};

pub(crate) const KIND: &str = "diagram";

const SHAPES: &[&str] = &["box", "diamond", "ellipse", "pill", "sticky", "text"];
/// The longest text a field may hold.
const LONGEST: usize = 4_000;
/// Values a window draws a page of, as `ui.diagram` takes them: its shapes
/// and links, their fields, and which are selected.
pub(crate) const MOST_VALUES: usize = 9_500;
/// How far out a shape may be, in pixels.
const FARTHEST: f64 = 1_000_000.0;

/// What a field holds.
#[derive(Clone, Copy)]
enum Holds {
    // keep-sorted start
    /// `#rrggbb`.
    Color,
    Flag,
    /// An item of this kind, on the same page.
    Item(&'static str),
    Page,
    Place,
    Shape,
    Size,
    Text,
    // keep-sorted end
}

/// The fields of a kind: name, what it holds, and whether it must be there.
type Field = (&'static str, Holds, bool);

fn fields(kind: &str) -> Option<&'static [Field]> {
    Some(match kind {
        "layer" => &[
            ("hidden", Holds::Flag, false),
            ("page", Holds::Page, true),
            ("title", Holds::Text, true),
        ],
        "link" => &[
            ("dashed", Holds::Flag, false),
            ("from", Holds::Item("shape"), true),
            ("label", Holds::Text, false),
            ("page", Holds::Page, true),
            ("to", Holds::Item("shape"), true),
        ],
        "page" => &[("title", Holds::Text, true)],
        "shape" => &[
            ("fill", Holds::Color, false),
            ("h", Holds::Size, true),
            ("kind", Holds::Shape, true),
            ("label", Holds::Text, false),
            ("layer", Holds::Item("layer"), false),
            ("page", Holds::Page, true),
            ("w", Holds::Size, true),
            ("x", Holds::Place, true),
            ("y", Holds::Place, true),
        ],
        _ => return None,
    })
}

/// Whether `item` is one a diagram can draw.
pub(crate) fn check(board: &Board, id: &str, item: &Item) -> Result<(), Refused> {
    let kind = item.kind();
    let Some(fields) = fields(kind) else {
        return Err(
            format!("`{id}` is a `{kind}`: a diagram has page, layer, shape and link").into(),
        );
    };
    let names = || {
        let names: Vec<&str> = fields.iter().map(|(name, ..)| *name).collect();
        names.join(", ")
    };
    if let Some((name, _)) = item
        .fields()
        .find(|(name, _)| !fields.iter().any(|(known, ..)| known == name))
    {
        return Err(format!("`{id}`: a {kind} has no `{name}`, but {}", names()).into());
    }
    for (name, holds, needed) in fields {
        let value = item.value(name);
        if value.is_null() {
            if *needed {
                return Err(format!("`{id}`: a {kind} needs `{name}`").into());
            }
            continue;
        }
        if let Err(wants) = holds.fits(board, item, value) {
            return Err(format!("`{name}` of `{id}` must be {wants}").into());
        }
    }
    Ok(())
}

impl Holds {
    fn fits(self, board: &Board, item: &Item, value: &Value) -> Result<(), String> {
        let ok = |yes: bool, wants: &str| yes.then_some(()).ok_or_else(|| wants.to_owned());
        let text = value.as_str();
        match self {
            Self::Color => ok(
                text.and_then(|text| text.strip_prefix('#'))
                    .is_some_and(|hex| {
                        hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
                    }),
                "a color such as \"#c7d2fe\"",
            ),
            Self::Flag => ok(value.is_boolean(), "true or false"),
            Self::Item(kind) => {
                let there = text.is_some_and(|id| on_page(board, item, id, kind));
                there
                    .then_some(())
                    .ok_or_else(|| format!("the id of a {kind} on the same page"))
            },
            Self::Page => ok(
                text.and_then(|id| board.there(id))
                    .is_some_and(|page| page.kind() == "page"),
                "the id of a page",
            ),
            Self::Place => ok(
                value.as_f64().is_some_and(|at| at.abs() <= FARTHEST),
                "a number of pixels",
            ),
            Self::Shape => ok(
                text.is_some_and(|text| SHAPES.contains(&text)),
                "box, diamond, ellipse, pill, sticky or text",
            ),
            Self::Size => ok(
                value
                    .as_f64()
                    .is_some_and(|size| size > 0.0 && size <= FARTHEST),
                "a number of pixels over 0",
            ),
            Self::Text => ok(
                text.is_some_and(|text| text.len() <= LONGEST),
                "a text of up to 4,000 bytes",
            ),
        }
    }
}

/// Whether each page is one a window can draw.
pub(crate) fn draws(board: &Board) -> Result<(), Refused> {
    let mut pages: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, item) in board.all_there() {
        if !matches!(item.kind(), "link" | "shape") {
            continue;
        }
        let page = item.text("page");
        let values = pages.entry(page).or_default();
        *values += 2 + item.fields().count();
        if *values > MOST_VALUES {
            return Err(format!(
                "the page `{page}` is full, at about 1,000 shapes and links: put more on another page"
            )
            .into());
        }
    }
    Ok(())
}

/// The items `item` is on, or between.
pub(crate) fn stands_on(item: &Item) -> impl Iterator<Item = &str> {
    ["from", "layer", "page", "to"]
        .into_iter()
        .map(|name| item.text(name))
        .filter(|id| !id.is_empty())
}

/// What goes with something removed, or moved to another page: all on a
/// page, and the links of a shape. What the change itself gave (`named`) is not among them, but refused.
pub(crate) fn lost(board: &Board, named: &BTreeSet<&str>) -> Vec<String> {
    let mut lost: BTreeSet<&str> = BTreeSet::new();
    for kinds in [&["layer", "shape"][..], &["link"]] {
        for (id, item) in board.all_there() {
            if !kinds.contains(&item.kind()) || named.contains(id) {
                continue;
            }
            let end = |name: &str| {
                let to = item.text(name);
                on_page(board, item, to, "shape") && !lost.contains(to)
            };
            let page = board.there(item.text("page"));
            let page = page.is_some_and(|page| page.kind() == "page");
            let ends = item.kind() != "link" || (end("from") && end("to"));
            if !(page && ends) {
                lost.insert(id);
            }
        }
    }
    lost.into_iter().map(str::to_owned).collect()
}

/// Whether `id` is a `kind` on the page `item` is on.
fn on_page(board: &Board, item: &Item, id: &str, kind: &str) -> bool {
    board
        .there(id)
        .is_some_and(|other| other.kind() == kind && other.text("page") == item.text("page"))
}

/// The shapes whose layer went, which are on the bottom one from then on.
pub(crate) fn strays(board: &Board, named: &BTreeSet<&str>) -> Vec<String> {
    board
        .all_there()
        .filter(|(id, item)| {
            let layer = item.text("layer");
            item.kind() == "shape"
                && !layer.is_empty()
                && !named.contains(id)
                && !on_page(board, item, layer, "layer")
        })
        .map(|(id, _)| id.to_owned())
        .collect()
}
