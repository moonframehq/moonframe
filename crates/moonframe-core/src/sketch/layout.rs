//! Where the boxes of a [`Sketch`] go: what flexbox does with rows, columns
//! and what grows in them, near enough for a picture. Core has no layout of its
//! own, as each renderer brings one.

use {
    super::Sketch,
    crate::{Ink, Token},
    std::fmt,
};

/// The most of them; the ones past it are at the bottom.
const MOST: usize = 160;

/// A filled rectangle, in the window's pixels.
pub(super) struct Mark {
    rect: Rect,
    ink: Ink,
}

impl fmt::Display for Mark {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Rect { x, y, w, h } = self.rect;
        let ink = String::from(self.ink);
        write!(f, "{x:.0},{y:.0},{w:.0},{h:.0},{ink}")
    }
}

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    /// What of it is within `other`, when anything is.
    fn within(self, other: Self) -> Option<Self> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let w = (self.x + self.w).min(other.x + other.w) - x;
        let h = (self.y + self.h).min(other.y + other.h) - y;
        (w >= 1.0 && h >= 1.0).then_some(Self { x, y, w, h })
    }
}

/// What stands for the first large thing that is no box, and its middle.
type Block = Option<(&'static str, f32, f32)>;

/// The marks of `sketch` in a window of `size`, in the order they paint.
pub(super) fn lay(sketch: &Sketch, size: (f32, f32)) -> (Vec<Mark>, Block) {
    let window = Rect {
        x: 0.0,
        y: 0.0,
        w: size.0,
        h: size.1,
    };
    let mut layout = Layout {
        window,
        marks: Vec::new(),
        block: None,
    };
    layout.place(sketch, window);
    (layout.marks, layout.block)
}

struct Layout {
    window: Rect,
    marks: Vec<Mark>,
    block: Block,
}

impl Layout {
    fn mark(&mut self, rect: Rect, ink: Ink) {
        if let Some(rect) = rect.within(self.window)
            && self.marks.len() < MOST
        {
            self.marks.push(Mark { rect, ink });
        }
    }

    fn place(&mut self, sketch: &Sketch, rect: Rect) {
        if rect.within(self.window).is_none() && !sketch.children.is_empty() {
            return;
        }
        if sketch.line.is_some() || sketch.icon {
            // A bar, or a square for an icon, halfway down its line.
            let h = sketch.height.unwrap_or(rect.h);
            let w = sketch.width.unwrap_or(h).min(rect.w);
            let y = rect.y + (rect.h - h) / 2.0;
            if let Some(ink) = sketch.ink {
                self.mark(Rect { w, h, y, ..rect }, ink);
            }
            return;
        }
        if let Some(ink) = sketch.ink {
            self.mark(rect, ink);
        }
        self.edges(sketch, rect);
        if let Some(block) = sketch.block
            && let Some(shown) = rect.within(self.window)
        {
            let middle = (shown.x + shown.w / 2.0, shown.y + shown.h / 2.0);
            self.block.get_or_insert((block, middle.0, middle.1));
        }
        let [top, right, bottom, left] = sketch.padding.unwrap_or_default();
        let inner = Rect {
            x: rect.x + left,
            y: rect.y + top,
            w: (rect.w - left - right).max(0.0),
            h: (rect.h - top - bottom).max(0.0),
        };
        if sketch.row && sketch.wrap {
            let mut y = inner.y;
            for (line, h) in lines(sketch, inner.w) {
                self.along(sketch, line, Rect { y, h, ..inner });
                y += h + sketch.gap;
            }
        } else {
            self.along(sketch, &sketch.children, inner);
        }
    }

    fn edges(&mut self, sketch: &Sketch, rect: Rect) {
        /// Thin, and still seen once it is small.
        const EDGE: f32 = 2.0;
        let Some(border) = sketch.border else {
            return;
        };
        let ink = sketch.border_ink.unwrap_or(Ink::token(Token::Border));
        let right = rect.x + rect.w - EDGE;
        let bottom = rect.y + rect.h - EDGE;
        for (edge, at) in [
            ("top", Rect { h: EDGE, ..rect }),
            ("bottom", Rect {
                y: bottom,
                h: EDGE,
                ..rect
            }),
            ("left", Rect { w: EDGE, ..rect }),
            ("right", Rect {
                x: right,
                w: EDGE,
                ..rect
            }),
        ] {
            if border == "all" || border == edge {
                self.mark(at, ink);
            }
        }
    }

    /// Places `children` one after the other in `inner`, along the axis of
    /// `parent`.
    fn along(&mut self, parent: &Sketch, children: &[Sketch], inner: Rect) {
        let row = parent.row;
        let room = if row {
            inner.w
        } else {
            inner.h
        };
        let mut sizes: Vec<f32> = children
            .iter()
            .map(|child| {
                let set = if row {
                    child.width
                } else {
                    child.height
                };
                if child.grow && !child.fixed && set.is_none() {
                    return 0.0;
                }
                let (w, h) = measure(child, inner.w);
                if row {
                    w
                } else {
                    h
                }
            })
            .collect();
        let gaps = parent.gap * children.len().saturating_sub(1) as f32;
        let mut left = room - gaps - sizes.iter().sum::<f32>();
        let grows = |child: &Sketch| child.grow && !child.fixed;
        let growing = children.iter().filter(|child| grows(child)).count();
        if left > 0.0 && growing > 0 {
            for (size, child) in sizes.iter_mut().zip(children) {
                if grows(child) {
                    *size += left / growing as f32;
                }
            }
            left = 0.0;
        } else if left < 0.0 && row {
            // What may shrink shares what is missing.
            let shrinks: f32 = sizes
                .iter()
                .zip(children)
                .filter_map(|(size, child)| (!child.fixed).then_some(size))
                .sum();
            if shrinks > 0.0 {
                let keep = (1.0 + left / shrinks).max(0.0);
                for (size, child) in sizes.iter_mut().zip(children) {
                    if !child.fixed {
                        *size *= keep;
                    }
                }
            }
        }
        let left = left.max(0.0);
        let (mut at, between) = match parent.justify {
            Some("center") => (left / 2.0, 0.0),
            Some("end") => (left, 0.0),
            Some("between") if children.len() > 1 => (0.0, left / (children.len() - 1) as f32),
            _ => (0.0, 0.0),
        };
        for (child, size) in children.iter().zip(sizes) {
            let align = child.own_align.or(parent.align);
            let measured = measure(
                child,
                if row {
                    size
                } else {
                    inner.w
                },
            );
            let (set, content, across) = if row {
                (
                    child.height.filter(|_| child.line.is_none() && !child.icon),
                    measured.1,
                    inner.h,
                )
            } else {
                (child.width, measured.0, inner.w)
            };
            let mut other = match align {
                None => set.unwrap_or(across),
                Some(_) => content.min(across),
            };
            if !row && let Some(most) = child.max_width {
                other = other.min(most);
            }
            let shift = match align {
                Some("center") => (across - other) / 2.0,
                Some("end") => across - other,
                _ => 0.0,
            };
            let rect = if row {
                Rect {
                    x: inner.x + at,
                    y: inner.y + shift,
                    w: size,
                    h: other,
                }
            } else {
                Rect {
                    x: inner.x + shift,
                    y: inner.y + at,
                    w: other,
                    h: size,
                }
            };
            self.place(child, rect);
            at += size + parent.gap + between;
        }
    }
}

/// The lines the children of a row that wraps make in `width`, and how tall
/// each is. Each child is measured once: a wrapping row in another, and so on,
/// would double the work at every level.
fn lines(row: &Sketch, width: f32) -> Vec<(&[Sketch], f32)> {
    let mut lines = Vec::new();
    let (mut from, mut used, mut tall) = (0, 0.0, 0.0_f32);
    for (at, child) in row.children.iter().enumerate() {
        let (wide, high) = measure(child, width);
        if at > from && used + wide > width {
            lines.push((&row.children[from..at], tall));
            (from, used, tall) = (at, 0.0, 0.0);
        }
        used += wide + row.gap;
        tall = tall.max(high);
    }
    lines.push((&row.children[from..], tall));
    lines
}

/// The width and height `sketch` asks for, with `width` to have.
fn measure(sketch: &Sketch, width: f32) -> (f32, f32) {
    if let Some(line) = sketch.line {
        return (sketch.max_width.or(sketch.width).unwrap_or(0.0), line);
    }
    if sketch.icon {
        let size = sketch.height.unwrap_or(0.0);
        return (size, size);
    }
    let [top, right, bottom, left] = sketch.padding.unwrap_or_default();
    let mut within = sketch.width.unwrap_or(width).min(width);
    within = sketch.max_width.map_or(within, |most| within.min(most)) - left - right;
    let within = within.max(0.0);
    let gaps = |count: usize| sketch.gap * count.saturating_sub(1) as f32;
    let (mut w, mut h) = (0.0_f32, 0.0_f32);
    if sketch.row && sketch.wrap {
        let lines = lines(sketch, within);
        h = lines.iter().map(|(_, tall)| tall).sum::<f32>() + gaps(lines.len());
        w = within;
    } else {
        for child in &sketch.children {
            let (wide, high) = measure(child, within);
            if sketch.row {
                w += wide;
                h = h.max(high);
            } else {
                w = w.max(wide);
                h += high;
            }
        }
        if sketch.row {
            w += gaps(sketch.children.len());
        } else {
            h += gaps(sketch.children.len());
        }
    }
    let w = sketch.width.unwrap_or(w + left + right);
    let h = sketch.height.unwrap_or(h + top + bottom);
    (sketch.max_width.map_or(w, |most| w.min(most)), h)
}
