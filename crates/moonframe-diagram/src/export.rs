//! A laid-out diagram as SVG, drawn as the view draws it (shapes, edges
//! with rounded corners and their heads, labels, groups, a sequence's
//! lifelines and notes) in the colors given, so an export matches the
//! app's theme, light or dark. Plain text, no GUI: rasterize it for a PNG.
//!
//! What the view works out is asked of it rather than worked out again: a
//! node's colors, and how wide and how high a line of text sits ([`Pen`]).

use {
    crate::{
        geometry::{Point, Rect},
        label,
        layout::Layout,
        model::{Diagram, DiagramKind, EdgeKind, Head, MessageKind, NodeKind, Tone},
    },
    std::fmt::Write as _,
};

/// The colors an export is drawn in, as `#rrggbb` (or any SVG color).
#[derive(Clone, Debug, PartialEq)]
pub struct Colors {
    pub background: String,
    pub card: String,
    pub outline: String,
    pub text: String,
    pub quiet: String,
    pub edge: String,
    pub accent: String,
    pub success: String,
    pub warning: String,
    pub danger: String,
}

impl Colors {
    pub fn light() -> Self {
        Self {
            background: "#ffffff".into(),
            card: "#ffffff".into(),
            outline: "#d4d4d8".into(),
            text: "#18181b".into(),
            quiet: "#71717a".into(),
            edge: "#71717a".into(),
            accent: "#4f46e5".into(),
            success: "#16a34a".into(),
            warning: "#d97706".into(),
            danger: "#dc2626".into(),
        }
    }

    pub fn dark() -> Self {
        Self {
            background: "#0a0a0a".into(),
            card: "#1c1c1f".into(),
            outline: "#3f3f46".into(),
            text: "#f4f4f5".into(),
            quiet: "#a1a1aa".into(),
            edge: "#a1a1aa".into(),
            accent: "#818cf8".into(),
            success: "#4ade80".into(),
            warning: "#fbbf24".into(),
            danger: "#f87171".into(),
        }
    }

    fn tone(&self, tone: Tone) -> &str {
        match tone {
            Tone::Accent => &self.accent,
            Tone::Success => &self.success,
            Tone::Warning => &self.warning,
            Tone::Danger => &self.danger,
            Tone::Muted => &self.quiet,
        }
    }
}

/// A color and how much of it shows, 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub color: String,
    pub opacity: f32,
}

impl Paint {
    pub fn solid(color: &str) -> Self {
        Self::faded(color, 1.0)
    }

    pub fn faded(color: &str, opacity: f32) -> Self {
        Self {
            color: color.to_owned(),
            opacity,
        }
    }

    /// As the attribute `name`, `fill` or `stroke`. The opacity is one of
    /// its own, as not every program reads colors with an alpha.
    fn attribute(&self, name: &str) -> String {
        let color = escape(&self.color);
        if self.opacity >= 1.0 {
            return format!(r#"{name}="{color}""#);
        }
        format!(r#"{name}="{color}" {name}-opacity="{:.3}""#, self.opacity)
    }
}

/// What a node is drawn in.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeColors {
    pub fill: Paint,
    pub outline: Paint,
    pub text: Paint,
}

/// A line of text as the view sets it.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub width: f32,
    /// How far under the line's middle its letters stand.
    pub rise: f32,
}

/// What the export asks of whoever draws the diagram on screen.
pub struct Pen<'a> {
    /// The font's family.
    pub font: &'a str,
    /// The colors of a node of a kind, with its tone and its own fill.
    pub node: &'a dyn Fn(NodeKind, Option<Tone>, Option<&str>) -> NodeColors,
    /// A line at a size, in the font's medium weight or its regular one.
    pub measure: &'a mut dyn FnMut(&str, f32, bool) -> Line,
}

impl Pen<'_> {
    fn width(&mut self, words: &str, size: f32, bold: bool) -> f32 {
        (self.measure)(words, size, bold).width
    }
}

/// Room around the diagram, in pixels.
const MARGIN: f32 = 24.0;
const FONT: f32 = 14.0;
/// The size of what is written beside a line, or under a label.
const SMALL: f32 = FONT * 0.86;

/// `font` with fallbacks every renderer knows. The system's UI font has a
/// private name (`.SystemUIFont`) no other program does: browsers call it
/// `system-ui`, and those that read font files, as the PNG's renderer,
/// `System Font` on a Mac.
fn families(font: &str) -> String {
    let named = if font.trim().is_empty() {
        String::new()
    } else {
        format!("'{}', ", font.replace('\'', ""))
    };
    format!(
        "{named}system-ui, -apple-system, 'System Font', 'Helvetica Neue', Helvetica, Arial, sans-serif"
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// How text is drawn: its color, size and weight.
#[derive(Clone, Copy)]
struct Ink<'a> {
    paint: &'a Paint,
    size: f32,
    bold: bool,
}

impl<'a> Ink<'a> {
    fn new(paint: &'a Paint, size: f32) -> Self {
        Self {
            paint,
            size,
            bold: false,
        }
    }

    fn bold(self) -> Self {
        Self { bold: true, ..self }
    }
}

/// `diagram` laid out as `layout`, as an SVG document; `highlight` ids in
/// the accent. Labels wrap and shorten to their boxes as `pen` measures.
pub fn svg(
    diagram: &Diagram,
    layout: &Layout,
    colors: &Colors,
    highlight: &[String],
    pen: &mut Pen<'_>,
) -> String {
    let b = drawn_bounds(diagram, layout, pen);
    let (ink, quiet) = (Paint::solid(&colors.text), Paint::solid(&colors.quiet));
    let (w, h) = (b.w + MARGIN * 2.0, b.h + MARGIN * 2.0);
    let (dx, dy) = (MARGIN - b.x, MARGIN - b.y);
    let at = |p: Point| Point::new(p.x + dx, p.y + dy);
    let lit = |id: &str| highlight.iter().any(|h| h == id);
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.0}" height="{h:.0}" viewBox="0 0 {w:.0} {h:.0}" font-family="{}" font-size="{FONT}">"#,
        escape(&families(pen.font))
    );
    let _ = write!(
        out,
        r#"<rect width="100%" height="100%" fill="{}"/>"#,
        colors.background
    );

    for group in &diagram.groups {
        if let Some(r) = layout.groups.get(&group.id) {
            let tint = group.tone.map_or(colors.quiet.as_str(), |t| colors.tone(t));
            let r = r.translate(dx, dy);
            let r = snapped(r);
            let fill = Paint::faded(tint, 0.06);
            rect(&mut out, r, 10.0, &fill, &fill, 0.0);
            dashes(&mut out, r, 10.0, &Paint::faded(tint, 0.35));
            let size = FONT * 0.8;
            let title = shorten(pen, &group.label, size, true, r.w - 20.0);
            let half = pen.width(&title, size, true) / 2.0;
            text(
                &mut out,
                pen,
                &title,
                Point::new(r.x + 10.0 + half, r.y + 12.0),
                f32::INFINITY,
                Ink::new(&quiet, size).bold(),
            );
        }
    }
    for (_, top, bottom) in &layout.lifelines {
        let (a, z) = (at(*top), at(*bottom));
        let _ = write!(
            out,
            r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{}" stroke-dasharray="4 4"/>"#,
            a.x, a.y, z.x, z.y, colors.outline
        );
    }
    for (message, route) in diagram.messages.iter().zip(&layout.messages) {
        let points: Vec<Point> = route.points.iter().map(|p| at(*p)).collect();
        let (dash, end) = match message.kind {
            MessageKind::Sync => (None, Head::Arrow),
            MessageKind::Async => (None, Head::Open),
            MessageKind::Reply => (Some("5 4"), Head::Open),
        };
        line(
            &mut out,
            &points,
            &Paint::faded(&colors.text, 0.75),
            1.5,
            dash,
            6.0,
            Head::None,
            end,
        );
        if let Some(label) = route.label {
            text(
                &mut out,
                pen,
                &message.label,
                at(label),
                f32::INFINITY,
                Ink::new(&ink, SMALL),
            );
        }
    }
    let mut labels = String::new();
    for edge in diagram
        .edges
        .iter()
        .filter(|e| e.kind != EdgeKind::Invisible)
    {
        let Some(route) = layout.edges.get(&edge.id) else {
            continue;
        };
        let points: Vec<Point> = route.points.iter().map(|p| at(*p)).collect();
        let color = if lit(&edge.id) {
            colors.accent.as_str()
        } else {
            edge.tone.map_or(colors.edge.as_str(), |t| colors.tone(t))
        };
        let width = match edge.kind {
            EdgeKind::Thick => 3.0,
            _ => 1.5,
        } + if lit(&edge.id) {
            0.5
        } else {
            0.0
        };
        let dash = match edge.kind {
            EdgeKind::Dashed => Some("6 4"),
            EdgeKind::Dotted => Some("1.5 3.5"),
            _ => None,
        };
        line(
            &mut out,
            &points,
            &Paint::solid(color),
            width,
            dash,
            10.0,
            edge.start,
            edge.end,
        );
        if let (Some(p), Some(label)) =
            (route.label, edge.label.as_deref().filter(|l| !l.is_empty()))
        {
            let p = at(p);
            let (wide, tall) = (pen.width(label, SMALL, true) + 10.0, SMALL * 1.5);
            let under = Rect::new(p.x - wide / 2.0, p.y - tall / 2.0, wide, tall);
            let fill = Paint::solid(&colors.background);
            rect(&mut labels, under, tall / 2.0, &fill, &fill, 0.0);
            let words = if color == colors.edge {
                quiet.clone()
            } else {
                Paint::solid(color)
            };
            text(
                &mut labels,
                pen,
                label,
                p,
                f32::INFINITY,
                Ink::new(&words, SMALL),
            );
        }
    }
    // A sequence's participants named only in messages have header boxes
    // too, as the layout gives them.
    let participants;
    let nodes = if diagram.kind == DiagramKind::Sequence {
        participants = diagram.participants();
        &participants
    } else {
        &diagram.nodes
    };
    for node in nodes {
        let Some(r) = layout.nodes.get(&node.id) else {
            continue;
        };
        let r = r.translate(dx, dy);
        let look = (pen.node)(node.kind, node.tone, node.fill.as_deref());
        let (outline, width) = if lit(&node.id) {
            (Paint::solid(&colors.accent), 2.0)
        } else {
            (look.outline, 1.0)
        };
        shape(&mut out, node.kind, r, &look.fill, &outline, width);
        // As the view draws it: the label in the middle (a diamond's in
        // its middle half; a note's from the top), the sublabel under it.
        let (room, tall) = label::room(node.kind, &r, 1.0);
        let note = node.kind == NodeKind::Note;
        let pad = 10.0;
        let middle = if note {
            Point::new(r.center().x, r.y + pad)
        } else {
            r.center()
        };
        let label = Ink::new(&look.text, FONT).bold();
        match &node.sublabel {
            Some(sub) => {
                let line = FONT * 1.3;
                text(
                    &mut out,
                    pen,
                    &node.label,
                    Point::new(middle.x, middle.y - line * 0.45),
                    room,
                    label,
                );
                text(
                    &mut out,
                    pen,
                    sub,
                    Point::new(middle.x, middle.y + line * 0.55),
                    room,
                    Ink::new(&quiet, SMALL),
                );
            },
            None => paragraph(&mut out, pen, &node.label, middle, note, room, tall, label),
        }
    }
    for (note, r) in diagram.notes.iter().zip(&layout.notes) {
        let r = r.translate(dx, dy);
        let look = (pen.node)(NodeKind::Note, None, None);
        shape(&mut out, NodeKind::Note, r, &look.fill, &look.outline, 1.0);
        text(
            &mut out,
            pen,
            &note.text,
            r.center(),
            r.w - 10.0,
            Ink::new(&look.text, FONT * 0.9),
        );
    }
    out.push_str(&labels);
    out.push_str("</svg>");
    out
}

/// The layout's bounds and every label drawn beside a line (a message's,
/// an edge's), which the layout does not count, so none is cut off.
fn drawn_bounds(diagram: &Diagram, layout: &Layout, pen: &mut Pen<'_>) -> Rect {
    let mut b = layout.bounds;
    let mut add = |at: Point, words: &str, pad: f32| {
        if !words.is_empty() {
            let wide = pen.width(words, SMALL, true) + pad;
            b = b.union(&Rect::new(at.x - wide / 2.0, at.y - 9.0, wide, 18.0));
        }
    };
    for (message, route) in diagram.messages.iter().zip(&layout.messages) {
        if let Some(at) = route.label {
            add(at, &message.label, 0.0);
        }
    }
    for edge in &diagram.edges {
        if let (Some(at), Some(label)) = (
            layout.edges.get(&edge.id).and_then(|r| r.label),
            edge.label.as_deref(),
        ) {
            add(at, label, 10.0);
        }
    }
    b
}

/// `at` on the nearest pixel of a Retina screen, where GPUI puts a box's
/// sides and a line of text.
fn snap(at: f32) -> f32 {
    ((at * 2.0).abs() - 0.5).ceil().copysign(at) / 2.0
}

fn snapped(r: Rect) -> Rect {
    let (x, y) = (snap(r.x), snap(r.y));
    Rect::new(x, y, snap(r.right()) - x, snap(r.bottom()) - y)
}

/// A box with its border inside `r`, as the view's quads have theirs; no
/// border with a `width` of 0.
fn rect(out: &mut String, r: Rect, radius: f32, fill: &Paint, outline: &Paint, width: f32) {
    let r = snapped(r);
    let at = |r: Rect, radius: f32| {
        format!(
            r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{:.2}""#,
            r.x,
            r.y,
            r.w,
            r.h,
            radius.max(0.0)
        )
    };
    let fill = fill.attribute("fill");
    if width <= 0.0 {
        let _ = write!(out, "{} {fill}/>", at(r, radius));
        return;
    }
    let edge = at(r.inflate(-width / 2.0), radius - width / 2.0);
    let stroke = format!(r#"{} stroke-width="{width}""#, outline.attribute("stroke"));
    if outline.opacity >= 1.0 {
        let _ = write!(out, "{edge} {fill} {stroke}/>");
        return;
    }
    // The fill reaches under all of a border that shows it.
    let _ = write!(
        out,
        r#"{} {fill}/>{edge} fill="none" {stroke}/>"#,
        at(r, radius)
    );
}

/// A one-pixel dashed border inside `r`, as GPUI dashes a quad's: two pixels
/// on and about one off, clockwise from the end of the top left corner, a
/// whole number of times round the outer edge. The border's middle is
/// shorter than that edge at the corners, so each side and corner is a
/// path of its own that takes up the dashes where the last one left them.
fn dashes(out: &mut String, r: Rect, radius: f32, paint: &Paint) {
    let radius = radius.min(r.w / 2.0).min(r.h / 2.0);
    let (wide, tall) = (r.w - radius * 2.0, r.h - radius * 2.0);
    let corner = radius * std::f32::consts::FRAC_PI_2;
    let around = (wide + tall + corner * 2.0) * 2.0;
    let period = around / (around / 3.0).floor().max(1.0);
    let inner = (radius - 0.5).max(0.0);
    let shrink = if radius > 0.0 {
        inner / radius
    } else {
        1.0
    };
    let (x0, y0, x1, y1) = (r.x, r.y, r.right(), r.bottom());
    // Where each side starts, and the way round.
    let sides = [
        (x0 + radius, y0 + 0.5, 1.0, 0.0, wide),
        (x1 - 0.5, y0 + radius, 0.0, 1.0, tall),
        (x1 - radius, y1 - 0.5, -1.0, 0.0, wide),
        (x0 + 0.5, y1 - radius, 0.0, -1.0, tall),
    ];
    let stroke = paint.attribute("stroke");
    let mut gone = 0.0;
    let mut piece = |d: String, length: f32, scale: f32| {
        let _ = write!(
            out,
            r#"<path d="{d}" fill="none" {stroke} stroke-dasharray="{:.3} {:.3}" stroke-dashoffset="{:.3}"/>"#,
            2.0 * scale,
            (period - 2.0) * scale,
            gone % period * scale
        );
        gone += length;
    };
    for (x, y, ux, uy, length) in sides {
        let (x, y, ex, ey) = (x, y, x + ux * length, y + uy * length);
        piece(format!("M{x:.2},{y:.2} L{ex:.2},{ey:.2}"), length, 1.0);
        if inner > 0.0 {
            // The corner turns right, into the next side.
            let (tx, ty) = (ex + (ux - uy) * inner, ey + (uy + ux) * inner);
            let turn = format!("M{ex:.2},{ey:.2} A{inner:.2},{inner:.2} 0 0 1 {tx:.2},{ty:.2}");
            piece(turn, corner, shrink);
        }
    }
}

fn shape(out: &mut String, kind: NodeKind, r: Rect, fill: &Paint, outline: &Paint, width: f32) {
    let stroke = format!(r#"{} stroke-width="{width}""#, outline.attribute("stroke"));
    let style = format!("{} {stroke}", fill.attribute("fill"));
    let mut corners = |radius: f32| rect(out, r, radius, fill, outline, width);
    let c = r.center();
    let svg = match kind {
        NodeKind::Text => return,
        NodeKind::Box => return corners(4.0),
        NodeKind::Rounded => return corners(12.0),
        NodeKind::Pill => return corners(r.h.min(r.w) / 2.0),
        NodeKind::Note => {
            corners(3.0);
            // A folded corner, top right.
            let fold = 14.0_f32.min(r.w / 3.0).min(r.h / 3.0);
            let shade = Paint::faded(&outline.color, outline.opacity * 0.5);
            format!(
                r#"<polygon points="{x:.2},{:.2} {:.2},{y:.2} {x:.2},{y:.2}" {}/>"#,
                r.y,
                r.right(),
                shade.attribute("fill"),
                x = r.right() - fold,
                y = r.y + fold
            )
        },
        NodeKind::Circle => format!(
            r#"<ellipse cx="{:.2}" cy="{:.2}" rx="{:.2}" ry="{:.2}" {style}/>"#,
            c.x,
            c.y,
            r.w / 2.0,
            r.h / 2.0
        ),
        NodeKind::Diamond => format!(
            r#"<polygon points="{:.2},{:.2} {:.2},{:.2} {:.2},{:.2} {:.2},{:.2}" {style}/>"#,
            c.x,
            r.y,
            r.right(),
            c.y,
            c.x,
            r.bottom(),
            r.x,
            c.y
        ),
        NodeKind::Cylinder => {
            let lid = (r.h * 0.18).min(14.0);
            // The lid is a whole ellipse over the body, as on screen: where
            // a border lets through what is under it, its top is twice as
            // strong.
            format!(
                r#"<path d="M{x0:.2},{t:.2} V{b:.2} A{rx:.2},{lid:.2} 0 0 0 {x1:.2},{b:.2} V{t:.2} A{rx:.2},{lid:.2} 0 0 0 {x0:.2},{t:.2} Z" {style}/><ellipse cx="{:.2}" cy="{t:.2}" rx="{rx:.2}" ry="{lid:.2}" fill="none" {stroke}/>"#,
                c.x,
                x0 = r.x,
                x1 = r.right(),
                t = r.y + lid,
                b = r.bottom() - lid,
                rx = r.w / 2.0
            )
        },
    };
    out.push_str(&svg);
}

/// `words` on one line centred on `at`, cut with an ellipsis to fit `room`
/// pixels.
fn text(out: &mut String, pen: &mut Pen<'_>, words: &str, at: Point, room: f32, ink: Ink<'_>) {
    if words.is_empty() {
        return;
    }
    let Ink { size, bold, .. } = ink;
    let words = shorten(pen, words, size, bold, room);
    let line = (pen.measure)(&words, size, bold);
    let weight = if bold {
        r#" font-weight="500""#
    } else {
        ""
    };
    // As wide as on screen whatever sets it, so it fits what is round it.
    let _ = write!(
        out,
        r#"<text x="{:.2}" y="{:.2}" {} font-size="{size:.2}" text-anchor="middle" textLength="{:.2}"{weight}>{}</text>"#,
        at.x,
        snap(at.y + line.rise),
        ink.paint.attribute("fill"),
        line.width,
        escape(&words)
    );
}

/// `words` cut with an ellipsis, at characters, to the longest start that
/// fits `room` pixels at `size`; whole when it fits.
fn shorten(pen: &mut Pen<'_>, words: &str, size: f32, bold: bool, room: f32) -> String {
    if pen.width(words, size, bold) <= room {
        return words.to_owned();
    }
    label::cut(words, room, &mut |cut| pen.width(cut, size, bold))
}

/// `words` in `room` by `height` pixels, as [`label::fit`] breaks them,
/// centred on `center`, or hanging from it with `top`.
#[allow(clippy::too_many_arguments)]
fn paragraph(
    out: &mut String,
    pen: &mut Pen<'_>,
    words: &str,
    center: Point,
    top: bool,
    room: f32,
    height: f32,
    ink: Ink<'_>,
) {
    if words.is_empty() {
        return;
    }
    let label::Fitted { size, lines } =
        label::fit(words, ink.size, room, height, &mut |line, size| {
            pen.width(line, size, true)
        });
    let ink = Ink { size, ..ink };
    let line = size * label::LINE;
    let total = line * lines.len() as f32;
    let start = if top {
        center.y
    } else {
        center.y - total / 2.0
    };
    for (i, words) in lines.iter().enumerate() {
        let middle = Point::new(center.x, start + line * (i as f32 + 0.5));
        text(out, pen, words, middle, room, ink);
    }
}

#[allow(clippy::too_many_arguments)]
fn line(
    out: &mut String,
    points: &[Point],
    paint: &Paint,
    width: f32,
    dash: Option<&str>,
    radius: f32,
    start: Head,
    end: Head,
) {
    if points.len() < 2 {
        return;
    }
    // The line stops short of a head, as the view's does, so it never
    // crosses a hollow one.
    let length = (width * 4.0).max(8.0);
    let n = points.len();
    let mut ends = points.to_vec();
    ends[0] = toward(points[0], points[1], length * inset(start));
    ends[n - 1] = toward(points[n - 1], points[n - 2], length * inset(end));
    let trimmed = &ends;
    let mut d = format!("M{:.2},{:.2}", trimmed[0].x, trimmed[0].y);
    for i in 1..trimmed.len() {
        let corner = trimmed[i];
        match trimmed.get(i + 1) {
            Some(&next) => {
                let room = trimmed[i - 1].distance(corner).min(corner.distance(next)) / 2.0;
                let r = radius.min(room);
                let a = toward(corner, trimmed[i - 1], r);
                let z = toward(corner, next, r);
                let _ = write!(
                    d,
                    " L{:.2},{:.2} Q{:.2},{:.2} {:.2},{:.2}",
                    a.x, a.y, corner.x, corner.y, z.x, z.y
                );
            },
            None => {
                let _ = write!(d, " L{:.2},{:.2}", corner.x, corner.y);
            },
        }
    }
    let dash = dash
        .map(|d| format!(r#" stroke-dasharray="{d}""#))
        .unwrap_or_default();
    let _ = write!(
        out,
        r#"<path d="{d}" fill="none" {} stroke-width="{width}"{dash}/>"#,
        paint.attribute("stroke")
    );
    let n = points.len();
    head(out, start, points[0], points[1], paint, width);
    head(out, end, points[n - 1], points[n - 2], paint, width);
}

/// How far, in head lengths, a line stops short of a head: the view's.
fn inset(head: Head) -> f32 {
    match head {
        Head::None | Head::Cross => 0.0,
        Head::Open => 0.2,
        Head::Circle => 0.9,
        Head::Diamond | Head::HollowDiamond => 1.6,
        Head::Arrow | Head::Triangle => 0.85,
    }
}

fn toward(from: Point, to: Point, by: f32) -> Point {
    let span = from.distance(to);
    if span <= f32::EPSILON {
        return from;
    }
    let t = (by / span).min(1.0);
    Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
}

fn head(out: &mut String, kind: Head, tip: Point, from: Point, paint: &Paint, width: f32) {
    let span = tip.distance(from);
    if kind == Head::None || span <= f32::EPSILON {
        return;
    }
    let length = (width * 4.0).max(8.0);
    let half = length * 0.6;
    let stroke = format!(r#"{} stroke-width="{width}""#, paint.attribute("stroke"));
    let (ux, uy) = ((tip.x - from.x) / span, (tip.y - from.y) * (1.0 / span));
    let back = |d: f32| Point::new(tip.x - ux * d, tip.y - uy * d);
    let side = |p: Point, s: f32| Point::new(p.x - uy * s, p.y + ux * s);
    let poly = |out: &mut String, pts: &[Point], filled: bool| {
        let list: Vec<String> = pts
            .iter()
            .map(|p| format!("{:.2},{:.2}", p.x, p.y))
            .collect();
        // A filled one has no outline, which would make it larger.
        let style = if filled {
            paint.attribute("fill")
        } else {
            format!(r#"fill="none" {stroke}"#)
        };
        let _ = write!(out, r#"<polygon points="{}" {style}/>"#, list.join(" "));
    };
    match kind {
        Head::None => {},
        Head::Arrow => poly(
            out,
            &[tip, side(back(length), half), side(back(length), -half)],
            true,
        ),
        Head::Triangle => poly(
            out,
            &[tip, side(back(length), half), side(back(length), -half)],
            false,
        ),
        Head::Open => {
            let (a, z) = (side(back(length), half), side(back(length), -half));
            let _ = write!(
                out,
                r#"<polyline points="{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}" fill="none" {stroke}/>"#,
                a.x, a.y, tip.x, tip.y, z.x, z.y
            );
        },
        Head::Diamond | Head::HollowDiamond => {
            let pts = [
                tip,
                side(back(length * 0.8), half * 0.7),
                back(length * 1.6),
                side(back(length * 0.8), -half * 0.7),
            ];
            poly(out, &pts, kind == Head::Diamond);
        },
        Head::Circle => {
            let c = back(length * 0.45);
            let _ = write!(
                out,
                r#"<circle cx="{:.2}" cy="{:.2}" r="{:.2}" fill="none" {stroke}/>"#,
                c.x,
                c.y,
                length * 0.4
            );
        },
        Head::Cross => {
            let c = back(length * 0.6);
            let d = length * 0.35;
            for s in [d, -d] {
                let (a, z) = (
                    side(Point::new(c.x - ux * d, c.y - uy * d), s),
                    side(Point::new(c.x + ux * d, c.y + uy * d), -s),
                );
                let _ = write!(
                    out,
                    r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" {stroke}/>"#,
                    a.x, a.y, z.x, z.y
                );
            }
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
