//! A mod's view as a small picture that is data: its boxes where they are, and
//! its icons and text as bars. Unlike a [`crate::Miniature`], which reduces a
//! view to a few lines, it keeps the layout, so a window is known by its shape.
//! Colors are the theme's by name, so it follows the theme.
//!
//! `{ width, height, marks, block? }`: `marks` is one string, as a list of
//! versions holds many: `x,y,width,height,color` of each, with `;` between, in
//! the order they are painted. `block` is the first large thing that is no box,
//! such as a map: `{ icon, x, y }`, its middle.

mod layout;

use {
    crate::{
        Align, Border, Direction, FontSize, Frame, Ink, Justify, Look, Node, Part, Resolved, Rules,
        Scroll, Space, Stack, States, Surface, Text, TextSize, Token, Variant, Weight, Workspace,
        miniature::toned,
    },
    serde_json::{Value, json},
};

use layout::Mark;

/// Pieces it is made of at most: what is past them is below what shows.
const MOST: usize = 160;
/// How far down a view is read.
const DEPTH: usize = 48;
/// The size of text in a window, in pixels.
const TEXT: f32 = 14.0;
/// The window it is drawn as, in its pixels.
const SIZE: (f32, f32) = (880.0, 604.0);
/// How wide a line of text runs before it wraps.
const LINE: f32 = 560.0;

/// One box, with what is in it. Sizes are the window's pixels.
#[derive(Debug, Default)]
struct Sketch {
    row: bool,
    width: Option<f32>,
    max_width: Option<f32>,
    height: Option<f32>,
    grow: bool,
    /// Keeps its size when there is no room.
    fixed: bool,
    wrap: bool,
    /// Top, right, bottom and left.
    padding: Option<[f32; 4]>,
    gap: f32,
    align: Option<&'static str>,
    own_align: Option<&'static str>,
    justify: Option<&'static str>,
    /// Its background; of an icon, the icon's color.
    ink: Option<Ink>,
    /// The edges with a border: `all`, `top`, and so on.
    border: Option<&'static str>,
    border_ink: Option<Ink>,
    /// It is an icon, `height` pixels tall.
    icon: bool,
    /// What it stands for, as large as the box: `map`, `terminal`.
    block: Option<&'static str>,
    /// It is a line of text, this high with the space around it.
    line: Option<f32>,
    children: Vec<Sketch>,
}

/// Where in a view the reader is, with what text inherits there.
#[derive(Clone, Copy)]
struct At<'a> {
    owner: &'a str,
    rules: &'a Rules,
    ink: Ink,
    size: f32,
    depth: usize,
}

struct Reader<'a> {
    workspace: &'a Workspace,
    left: usize,
}

/// The mod `name`'s view as `workspace` last drew it; none when it draws
/// nothing.
pub(crate) fn sketch(workspace: &Workspace, name: &str) -> Option<Value> {
    let (marks, block) = layout::lay(&Sketch::of(workspace, name)?, SIZE);
    let marks: Vec<String> = marks.iter().map(Mark::to_string).collect();
    let mut sketch = json!({ "width": SIZE.0, "height": SIZE.1, "marks": marks.join(";") });
    if let Some((icon, x, y)) = block {
        sketch["block"] = json!({ "icon": icon, "x": x.round(), "y": y.round() });
    }
    Some(sketch)
}

impl Sketch {
    fn of(workspace: &Workspace, name: &str) -> Option<Self> {
        let slot = workspace.slot(name)?;
        let mut reader = Reader {
            workspace,
            left: MOST,
        };
        let at = At {
            owner: name,
            rules: slot.rules(),
            ink: Ink::FOREGROUND,
            size: TEXT,
            depth: 0,
        };
        reader.read(slot.view()?, at).filter(Self::shows)
    }

    /// Whether anything of it is to be seen.
    fn shows(&self) -> bool {
        self.ink.is_some()
            || self.border.is_some()
            || self.icon
            || self.children.iter().any(Self::shows)
    }

    fn block(icon: &'static str, width: Option<f32>, height: Option<f32>) -> Self {
        Self {
            width,
            height,
            grow: width.is_none() || height.is_none(),
            ink: Some(Ink::MUTED.faded(0.12)),
            block: Some(icon),
            ..Self::default()
        }
    }

    fn icon(size: f32, ink: Ink) -> Self {
        Self {
            icon: true,
            height: Some(size),
            fixed: true,
            ink: Some(ink),
            ..Self::default()
        }
    }

    fn filled(mut self, ink: Ink, padding: [f32; 4]) -> Self {
        self.ink = Some(ink);
        self.padding = Some(padding);
        self.align = Some("center");
        self.own_align = Some("start");
        self
    }
}

fn aligned(align: Align) -> Option<&'static str> {
    match align {
        Align::Stretch => None,
        Align::Start => Some("start"),
        Align::Center => Some("center"),
        Align::End => Some("end"),
    }
}

fn surface(surface: Surface) -> Ink {
    Ink::token(match surface {
        Surface::Background => Token::Background,
        Surface::Sidebar => Token::Sidebar,
        Surface::Muted => Token::Muted,
        Surface::Secondary => Token::Secondary,
    })
}

impl<'a> Reader<'a> {
    fn look(&self, part: Part, look: &Look, selected: bool, at: At) -> Resolved {
        let states = States {
            selected,
            ..States::default()
        };
        self.workspace
            .stylesheet()
            .resolve_in(part, look, states, at.rules)
    }

    /// The box itself: its frame, and what its look sets.
    fn frame(&self, frame: &Frame, look: &Resolved, gap: Space, padding: Space) -> Sketch {
        let style = &look.base;
        let sides = |default: f32| {
            let side = |side: Option<f32>| side.unwrap_or(default);
            let by = &style.padding;
            [side(by.top), side(by.right), side(by.bottom), side(by.left)]
        };
        let padding = match frame.padding {
            Some(padding) => [padding.pixels(); 4],
            None => sides(padding.pixels()),
        };
        let border = match frame.border.or(style.border) {
            None | Some(Border::None) => None,
            Some(Border::All) => Some("all"),
            Some(Border::Top) => Some("top"),
            Some(Border::Bottom) => Some("bottom"),
            Some(Border::Left) => Some("left"),
            Some(Border::Right) => Some("right"),
        };
        let ink = style.background.map(Ink).or(frame.surface.map(surface));
        Sketch {
            width: frame.width.or(style.width),
            max_width: frame.max_width,
            height: frame.height.or(style.height),
            grow: frame.grow,
            fixed: !frame.shrink,
            padding: (padding != [0.0; 4]).then_some(padding),
            gap: frame
                .gap
                .map_or(style.gap.unwrap_or(gap.pixels()), Space::pixels),
            own_align: if frame.hug {
                Some("start")
            } else {
                frame.self_align.and_then(aligned)
            },
            ink: ink.filter(|ink| ink.shows()),
            border,
            border_ink: style.border_color.map(Ink).filter(|_| border.is_some()),
            ..Sketch::default()
        }
    }

    fn inside(at: At<'a>, look: &Resolved) -> At<'a> {
        At {
            ink: look.base.color.map_or(at.ink, Ink),
            size: look
                .base
                .size
                .map_or(at.size, |size| size.pixels(TEXT, 1.0)),
            depth: at.depth + 1,
            ..at
        }
    }

    fn all(&mut self, nodes: &[Node], at: At<'a>) -> Vec<Sketch> {
        nodes
            .iter()
            .filter_map(|node| self.read(node, at))
            .collect()
    }

    fn read(&mut self, node: &Node, at: At<'a>) -> Option<Sketch> {
        if at.depth > DEPTH || self.left == 0 {
            return None;
        }
        let workspace = self.workspace;
        let mounted = match node {
            Node::Mount(name) => workspace
                .mod_names()
                .find(|known| known == name)
                .and_then(|known| Some((known, workspace.slot(known)?))),
            Node::Instance(instance) => workspace.instance(at.owner, instance),
            _ => None,
        };
        if let Some((owner, slot)) = mounted {
            let at = At {
                owner,
                rules: slot.rules(),
                depth: at.depth + 1,
                ..at
            };
            return self.read(slot.view()?, at);
        }
        self.left -= 1;
        Some(match node {
            Node::Stack(stack) => return self.stack(stack, at),
            Node::Panel(panel) => {
                let look = self.look(Part::Panel, &panel.look, false, at);
                let inside = Self::inside(at, &look);
                let mut sketch = self.frame(&panel.frame, &look, Space::Normal, Space::Normal);
                let title = panel.title.as_deref();
                sketch.children = title
                    .map(|title| said(title, at.size, at.ink, true))
                    .into_iter()
                    .collect();
                sketch.children.extend(self.all(&panel.children, inside));
                sketch
            },
            Node::Split(split) => {
                let row = split.direction == Direction::Row;
                let panes = split.panes.iter().filter(|pane| pane.visible);
                let children = panes
                    .map(|pane| {
                        let look = self.look(Part::Pane, &pane.look, false, at);
                        let inside = Self::inside(at, &look);
                        let mut sketch = self.frame(&pane.frame, &look, Space::Normal, Space::None);
                        let size = pane.size;
                        if row {
                            sketch.width = size;
                        } else {
                            sketch.height = size;
                        }
                        sketch.grow = size.is_none();
                        sketch.children = self.all(&pane.children, inside);
                        sketch
                    })
                    .collect();
                Sketch {
                    row,
                    grow: true,
                    children,
                    ..Sketch::default()
                }
            },
            Node::List(list) => {
                let look = self.look(Part::List, &list.look, false, at);
                let inside = Self::inside(at, &look);
                let mut sketch = self.frame(&list.frame, &look, Space::None, Space::None);
                sketch.grow = true;
                sketch.children = self.all(&list.rows, inside);
                sketch
            },
            Node::Popover(popover) => {
                let mut anchor = self.all(&popover.anchor, at);
                match anchor.len() {
                    0 => return None,
                    1 => anchor.remove(0),
                    _ => Sketch {
                        children: anchor,
                        ..Sketch::default()
                    },
                }
            },
            Node::Text(text) => return self.text(text, at),
            Node::Markdown(markdown) => Sketch {
                gap: 6.0,
                children: markdown
                    .text
                    .lines()
                    .filter(|line| !line.trim().is_empty())
                    .take(24)
                    .map(|line| {
                        let words = line.trim_start_matches('#');
                        let heads = words.len() < line.len();
                        let size = if heads {
                            at.size * 1.4
                        } else {
                            at.size
                        };
                        said(words, size, at.ink, heads)
                    })
                    .collect(),
                ..Sketch::default()
            },
            Node::Icon(icon) => {
                let look = self.look(Part::Icon, &icon.look, false, at);
                let size = icon.size.or(look.base.size);
                let ink = icon.tone.map(toned).or(look.base.color.map(Ink));
                let size = size.map_or(16.0, |size| match size {
                    FontSize::Step(step) => 16.0 * step.scale(),
                    FontSize::Pixels(pixels) => pixels,
                });
                Sketch::icon(size, ink.unwrap_or(at.ink))
            },
            Node::Badge(badge) => {
                let look = self.look(Part::Badge, &badge.look, false, at);
                let ink = badge.tone.map(toned).or(look.base.color.map(Ink));
                let ink = ink.unwrap_or(at.ink);
                Sketch {
                    children: vec![said(&badge.text, 11.0, ink, false)],
                    ..Sketch::default()
                }
                .filled(ink.faded(0.14), [2.0, 6.0, 2.0, 6.0])
            },
            Node::Button(button) => {
                let (fill, ink) = match button.variant {
                    Variant::Primary => (
                        Some(Ink::token(Token::Accent)),
                        Ink::token(Token::AccentForeground),
                    ),
                    Variant::Ghost => (None, at.ink),
                    _ => (Some(Ink::token(Token::Secondary)), at.ink),
                };
                let icon = button.icon.as_ref();
                let icon = icon.map(|_| Sketch::icon(14.0, ink));
                let label =
                    (!button.label.is_empty()).then(|| said(&button.label, 13.0, ink, false));
                let sketch = Sketch {
                    row: true,
                    fixed: true,
                    gap: 6.0,
                    children: icon.into_iter().chain(label).collect(),
                    ..Sketch::default()
                };
                match fill {
                    Some(fill) => sketch.filled(fill, [6.0, 12.0, 6.0, 12.0]),
                    None => Sketch {
                        padding: Some([6.0; 4]),
                        align: Some("center"),
                        own_align: Some("start"),
                        ..sketch
                    },
                }
            },
            Node::Item(item) => {
                let look = self.look(Part::Item, &item.look, item.selected, at);
                let ink = look.base.color.map_or(at.ink, Ink);
                let background = look.base.background.map(Ink);
                Sketch {
                    row: true,
                    padding: Some([5.0, 8.0, 5.0, 8.0]),
                    ink: background.filter(|ink| ink.shows()),
                    children: vec![said(&item.label, at.size, ink, false)],
                    ..Sketch::default()
                }
            },
            Node::Input(_) => Sketch {
                height: Some(32.0),
                grow: true,
                border: Some("all"),
                padding: Some([8.0; 4]),
                children: vec![said("What is typed", at.size, Ink::MUTED.faded(0.6), false)],
                ..Sketch::default()
            },
            Node::Divider => Sketch {
                border: Some("top"),
                fixed: true,
                ..Sketch::default()
            },
            Node::Spacer => Sketch {
                grow: true,
                ..Sketch::default()
            },
            Node::Browser(_) => Sketch::block("globe", None, None),
            Node::Document(_) | Node::View(_) => Sketch::block("file-text", None, None),
            Node::Image(image) => Sketch::block("image", image.width, image.height.or(Some(160.0))),
            Node::Line(line) => {
                Sketch::block("chart-line", line.width, line.height.or(Some(120.0)))
            },
            Node::Paths(paths) => {
                Sketch::block("chart-line", paths.width, paths.height.or(Some(120.0)))
            },
            Node::Cells(cells) => Sketch::block(
                "layout-dashboard",
                Some(cells.width()),
                Some(cells.height()),
            ),
            Node::Map(_) => Sketch::block("map", None, None),
            Node::Terminal(_) => Sketch::block("terminal", None, None),
            Node::Video(_) => Sketch::block("video", None, None),
            Node::Machine(machine) => Sketch::block("monitor", machine.width, machine.height),
            _ => return None,
        })
    }

    fn stack(&mut self, stack: &Stack, at: At<'a>) -> Option<Sketch> {
        let row = stack.direction == Direction::Row;
        let part = if row {
            Part::Row
        } else {
            Part::Column
        };
        let look = self.look(part, &stack.look, stack.selected, at);
        let faint = look.base.opacity.is_some_and(|opacity| opacity < 0.1);
        // Over the others, and placed by what only the window knows.
        if faint || stack.frame.float.is_some() || stack.frame.area.is_some() {
            return None;
        }
        let inside = Self::inside(at, &look);
        let mut sketch = self.frame(&stack.frame, &look, Space::Normal, Space::None);
        sketch.row = row;
        sketch.wrap = stack.wrap;
        sketch.align = aligned(stack.align);
        sketch.justify = match stack.justify {
            Justify::Start => None,
            Justify::Center => Some("center"),
            Justify::End => Some("end"),
            Justify::Between => Some("between"),
        };
        sketch.children = self.all(&stack.children, inside);
        if stack.frame.scroll != Scroll::No {
            for child in &mut sketch.children {
                child.fixed = true;
            }
        }
        // A box that only holds another is that one.
        let plain = sketch.ink.is_none()
            && sketch.border.is_none()
            && sketch.padding.is_none()
            && sketch.width.is_none()
            && sketch.max_width.is_none()
            && sketch.height.is_none()
            && !sketch.grow
            && sketch.align.is_none()
            && sketch.justify.is_none();
        if plain && sketch.children.len() == 1 && !sketch.children[0].grow {
            return sketch.children.pop();
        }
        Some(sketch)
    }

    fn text(&self, text: &Text, at: At<'a>) -> Option<Sketch> {
        if text.text.trim().is_empty() {
            return None;
        }
        let look = self.look(Part::Text, &text.look, false, at);
        let ink = text.tone.map(toned).or(look.base.color.map(Ink));
        let size = text.size.or(look.base.size);
        let size = size.map_or(at.size, |size| size.pixels(TEXT, 1.0));
        let bold = matches!(
            text.weight.or(look.base.weight),
            Some(Weight::Semibold | Weight::Bold)
        );
        let mut line = said(&text.text, size, ink.unwrap_or(at.ink), bold);
        // One that must stay whole keeps its width, as a column of numbers.
        line.max_width = look.base.width;
        Some(line)
    }
}

/// `text` as a bar, or as a few when it wraps.
fn said(text: &str, size: f32, ink: Ink, bold: bool) -> Sketch {
    let letters = text.trim().chars().take(400).count() as f32;
    let whole_width = (letters * size * 0.52).max(size * 0.5);
    // A bar is heavier than the text it stands for.
    let heavy = bold || size >= TextSize::Title.scale() * TEXT;
    let ink = if heavy {
        ink.faded(0.85)
    } else if ink == Ink::MUTED {
        ink.faded(0.45)
    } else {
        ink.faded(0.6)
    };
    let bar = |width: f32| Sketch {
        width: Some(width),
        height: Some(size * 0.5),
        line: Some(size * 1.4),
        ink: Some(ink),
        ..Sketch::default()
    };
    if whole_width <= LINE {
        return bar(whole_width);
    }
    let lines = (whole_width / LINE).ceil().min(5.0) as usize;
    Sketch {
        children: (1..=lines)
            .map(|at| {
                bar(if at == lines {
                    LINE * 0.6
                } else {
                    LINE
                })
            })
            .collect(),
        ..Sketch::default()
    }
}
