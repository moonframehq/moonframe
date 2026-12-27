//! One frame, a layer at a time: groups, then a sequence's lifelines, edges, nodes, labels,
//! and on top the selection and the gesture under way. Only what falls in
//! the view is painted; text too small to read is left out.

mod shapes;

pub(crate) use shapes::{text_line, text_width};
use {
    super::{
        DiagramView, Mode, Tool,
        camera::Camera,
        hit, input,
        pins::{self, Pin},
        scene::Scene,
        style::Palette,
    },
    crate::{
        geometry::{Point, Rect},
        label,
        layout::Layout,
        model::{Diagram, EdgeKind, Head, MessageKind, NodeKind},
    },
    gpui_kit::{component::ActiveTheme as _, *},
    shapes::{Stroke, bounds_of},
    std::{cell::RefCell, collections::HashSet, rc::Rc, sync::Arc},
};

/// What a frame needs from the view besides its scene, owned so the paint
/// closure can keep it.
pub(crate) struct Shown {
    diagram: Arc<Diagram>,
    layout: Arc<Layout>,
    selected: HashSet<String>,
    highlight: HashSet<String>,
    hover: Option<String>,
    /// The one chosen node whose handles and ports show.
    handles: Option<String>,
    editing: Option<String>,
    font: f32,
    /// The labels as fitted in earlier frames.
    kept: Rc<RefCell<label::Kept>>,
    pins: Rc<[Pin]>,
    open_pin: Option<String>,
}

impl Shown {
    /// A diagram with nothing chosen, as a picture shows it.
    pub(crate) fn still(diagram: Arc<Diagram>, layout: Arc<Layout>) -> Self {
        Self {
            diagram,
            layout,
            selected: HashSet::new(),
            highlight: HashSet::new(),
            hover: None,
            handles: None,
            editing: None,
            font: 14.0,
            kept: Rc::default(),
            pins: Rc::from([]),
            open_pin: None,
        }
    }

    pub(crate) fn of(view: &DiagramView) -> Self {
        let handles =
            (view.mode == Mode::Edit && view.tool == Tool::Select && view.gesture.is_none())
                .then(|| input::alone(view).map(str::to_owned))
                .flatten();
        Self {
            diagram: view.diagram.clone(),
            layout: view.layout.clone(),
            selected: view.selected.clone(),
            highlight: view.highlight.clone(),
            hover: view.hover.clone(),
            handles,
            editing: view.editing.as_ref().map(|(id, ..)| id.clone()),
            font: 14.0,
            kept: view.labels.clone(),
            pins: view.pins.clone(),
            open_pin: view.open_pin().map(str::to_owned),
        }
    }
}

/// A label of an edge: its middle, words and color.
type EdgeLabel<'a> = (Point, &'a str, Hsla);

/// What every layer of a frame is drawn with.
struct Frame<'a> {
    scene: &'a Scene,
    shown: &'a Shown,
    camera: Camera,
    palette: Palette,
    origin: gpui_kit::Point<Pixels>,
    screen: Rect,
    zoom: f32,
    font: f32,
}

pub(crate) fn paint(
    scene: &Scene,
    shown: &Shown,
    camera: Camera,
    b: Bounds<Pixels>,
    palette: Palette,
    window: &mut Window,
    cx: &mut App,
) {
    let zoom = camera.zoom;
    let frame = Frame {
        scene,
        shown,
        camera,
        palette,
        origin: b.origin,
        screen: Rect::new(0.0, 0.0, f32::from(b.size.width), f32::from(b.size.height)),
        zoom,
        font: shown.font * zoom,
    };
    let mut kept = shown.kept.borrow_mut();
    kept.frame(&cx.theme().font_family, shown.diagram.nodes.len());
    window.with_content_mask(Some(ContentMask { bounds: b }), |window| {
        frame.groups(window, cx);
        frame.lifelines(window);
        frame.messages(window, cx);
        let labels = frame.edges(window, cx);
        frame.nodes(&mut kept, window, cx);
        frame.notes(window, cx);
        frame.edge_labels(labels, window, cx);
        frame.selection(window);
        frame.handles(window);
        frame.guides(window);
        frame.gesture(window);
        frame.pins(window, cx);
    });
}

/// `text` in a circle around `center`, at a size no zoom changes.
pub(super) fn small_text(
    text: &str,
    center: Point,
    size: f32,
    color: Hsla,
    origin: gpui_kit::Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let room = f32::INFINITY;
    shapes::text(text, center, size, room, color, true, origin, window, cx);
}

impl<'a> Frame<'a> {
    fn on_screen(&self, r: Rect) -> Rect {
        self.camera.rect_to_screen(r)
    }

    fn outline(&self, r: Rect, radius: f32, width: f32, color: Hsla, window: &mut Window) {
        window.paint_quad(quad(
            bounds_of(self.origin, r),
            px(radius),
            transparent_black(),
            px(width),
            color,
            BorderStyle::Solid,
        ));
    }

    fn groups(&self, window: &mut Window, cx: &mut App) {
        let Self {
            shown,
            palette,
            origin,
            screen,
            zoom,
            font,
            ..
        } = *self;
        for group in &shown.diagram.groups {
            let Some(r) = shown
                .layout
                .groups
                .get(&group.id)
                .map(|r| self.on_screen(*r))
            else {
                continue;
            };
            if !r.overlaps(&screen) {
                continue;
            }
            let tint = group.tone.map_or(palette.quiet, |t| palette.tone(t, cx));
            window.paint_quad(quad(
                bounds_of(origin, r),
                px(10.0 * zoom),
                tint.opacity(0.06),
                px(1.0),
                tint.opacity(0.35),
                BorderStyle::Dashed,
            ));
            let label = Point::new(r.x + 10.0 * zoom, r.y + 12.0 * zoom);
            let width = text_width(&group.label, font * 0.8, window, cx);
            shapes::text(
                &group.label,
                Point::new(label.x + width / 2.0, label.y),
                font * 0.8,
                r.w,
                palette.quiet,
                true,
                origin,
                window,
                cx,
            );
        }
    }

    /// A sequence's lifelines.
    fn lifelines(&self, window: &mut Window) {
        let Self {
            shown,
            camera,
            palette,
            origin,
            ..
        } = *self;
        for (_, top, bottom) in &shown.layout.lifelines {
            let (a, z) = (camera.to_screen(*top), camera.to_screen(*bottom));
            let stroke = Stroke {
                color: palette.outline,
                width: 1.0,
                dash: Some((4.0, 4.0)),
                radius: 0.0,
            };
            shapes::line(&[a, z], stroke, Head::None, Head::None, origin, window);
        }
    }

    /// A sequence's messages.
    fn messages(&self, window: &mut Window, cx: &mut App) {
        let Self {
            shown,
            camera,
            palette,
            origin,
            zoom,
            font,
            ..
        } = *self;
        for (message, route) in shown.diagram.messages.iter().zip(&shown.layout.messages) {
            let points: Vec<Point> = route.points.iter().map(|p| camera.to_screen(*p)).collect();
            let (dash, end) = match message.kind {
                MessageKind::Sync => (None, Head::Arrow),
                MessageKind::Async => (None, Head::Open),
                MessageKind::Reply => (Some((5.0, 4.0)), Head::Open),
            };
            let stroke = Stroke {
                color: palette.text.opacity(0.75),
                width: 1.5,
                dash,
                radius: 6.0 * zoom,
            };
            shapes::line(&points, stroke, Head::None, end, origin, window);
            if let Some(label) = route.label {
                let at = camera.to_screen(label);
                shapes::text(
                    &message.label,
                    at,
                    font * 0.86,
                    f32::INFINITY,
                    palette.text,
                    false,
                    origin,
                    window,
                    cx,
                );
            }
        }
    }

    /// The edges, and their labels to draw later, over what they cross.
    fn edges(&self, window: &mut Window, cx: &mut App) -> Vec<EdgeLabel<'a>> {
        let Self {
            scene,
            shown,
            camera,
            palette,
            origin,
            screen,
            zoom,
            ..
        } = *self;
        let mut labels = Vec::new();
        for edge in &shown.diagram.edges {
            if edge.kind == EdgeKind::Invisible {
                continue;
            }
            let Some(route) = scene.routes.get(&edge.id) else {
                continue;
            };
            let points: Vec<Point> = route.points.iter().map(|p| camera.to_screen(*p)).collect();
            let reach = points.iter().fold(None::<Rect>, |r, p| {
                let dot = Rect::new(p.x, p.y, 0.0, 0.0);
                Some(r.map_or(dot, |r| r.union(&dot)))
            });
            if !reach.is_some_and(|r| r.inflate(20.0).overlaps(&screen)) {
                continue;
            }
            let chosen = shown.selected.contains(&edge.id) || shown.highlight.contains(&edge.id);
            let base = edge.tone.map_or(palette.edge, |t| palette.tone(t, cx));
            let color = if chosen {
                palette.accent
            } else {
                base
            };
            let width = match edge.kind {
                EdgeKind::Thick => 3.0,
                _ => 1.5,
            } + if chosen {
                0.5
            } else {
                0.0
            };
            let dash = match edge.kind {
                EdgeKind::Dashed => Some((6.0, 4.0)),
                EdgeKind::Dotted => Some((1.5, 3.5)),
                _ => None,
            };
            let stroke = Stroke {
                color: color.opacity(color.a * scene.edge_alpha),
                width,
                dash,
                radius: (10.0 * zoom).clamp(2.0, 12.0),
            };
            shapes::line(&points, stroke, edge.start, edge.end, origin, window);
            if let (Some(label), Some(text)) =
                (route.label, edge.label.as_deref().filter(|l| !l.is_empty()))
            {
                labels.push((camera.to_screen(label), text, color));
            }
        }
        labels
    }

    /// The nodes, bottom first.
    fn nodes(&self, kept: &mut label::Kept, window: &mut Window, cx: &mut App) {
        let Self {
            scene,
            shown,
            palette,
            origin,
            screen,
            zoom,
            font,
            ..
        } = *self;
        for node in &shown.diagram.nodes {
            let Some(world) = scene.rects.get(&node.id) else {
                continue;
            };
            let r = self.on_screen(*world);
            if !r.inflate(4.0).overlaps(&screen) {
                continue;
            }
            let (fill, outline, text) =
                palette.node(node.kind, node.tone, node.fill.as_deref(), cx);
            let lit = shown.highlight.contains(&node.id);
            let (outline, width) = if lit {
                (palette.accent, 2.0)
            } else {
                (outline, 1.0)
            };
            shapes::node(node.kind, r, zoom, fill, outline, width, origin, window);
            if shown.hover.as_deref() == Some(node.id.as_str())
                && !shown.selected.contains(&node.id)
            {
                self.outline(
                    r.inflate(2.0),
                    6.0 * zoom,
                    1.0,
                    palette.accent.opacity(0.5),
                    window,
                );
            }
            if shown.editing.as_deref() == Some(node.id.as_str()) {
                continue;
            }
            // The label in the middle (a diamond's in its middle half; a
            // note's from the top), the sublabel under it.
            let (room, tall) = label::room(node.kind, &r, zoom);
            let note = node.kind == NodeKind::Note;
            let pad = 10.0 * zoom;
            let middle = if note {
                Point::new(r.center().x, r.y + pad)
            } else {
                r.center()
            };
            if let Some(sub) = &node.sublabel {
                let line = font * 1.3;
                shapes::text(
                    &node.label,
                    Point::new(middle.x, middle.y - line * 0.45),
                    font,
                    room,
                    text,
                    true,
                    origin,
                    window,
                    cx,
                );
                shapes::text(
                    sub,
                    Point::new(middle.x, middle.y + line * 0.55),
                    font * 0.86,
                    room,
                    palette.quiet,
                    false,
                    origin,
                    window,
                    cx,
                );
            } else {
                shapes::paragraph(
                    kept,
                    &node.id,
                    &node.label,
                    middle,
                    note,
                    font,
                    room,
                    tall,
                    text,
                    true,
                    origin,
                    window,
                    cx,
                );
            }
        }
    }

    /// A sequence's notes.
    fn notes(&self, window: &mut Window, cx: &mut App) {
        let Self {
            shown,
            palette,
            origin,
            zoom,
            font,
            ..
        } = *self;
        for (note, rect) in shown.diagram.notes.iter().zip(&shown.layout.notes) {
            let r = self.on_screen(*rect);
            let (fill, outline, text) = palette.node(NodeKind::Note, None, None, cx);
            shapes::node(NodeKind::Note, r, zoom, fill, outline, 1.0, origin, window);
            shapes::text(
                &note.text,
                r.center(),
                font * 0.9,
                r.w - 10.0,
                text,
                false,
                origin,
                window,
                cx,
            );
        }
    }

    fn edge_labels(&self, labels: Vec<EdgeLabel<'a>>, window: &mut Window, cx: &mut App) {
        let Self {
            palette,
            origin,
            font,
            ..
        } = *self;
        for (center, text, color) in labels {
            let size = font * 0.86;
            if size < 4.0 {
                continue;
            }
            let width = text_width(text, size, window, cx) + 10.0;
            let pill = Rect::new(
                center.x - width / 2.0,
                center.y - size * 0.75,
                width,
                size * 1.5,
            );
            window.paint_quad(quad(
                bounds_of(origin, pill),
                px(size * 0.75),
                palette.background,
                px(0.0),
                transparent_black(),
                BorderStyle::Solid,
            ));
            let quiet = if color == palette.edge {
                palette.quiet
            } else {
                color
            };
            shapes::text(
                text,
                center,
                size,
                f32::INFINITY,
                quiet,
                false,
                origin,
                window,
                cx,
            );
        }
    }

    /// An outline round each chosen node.
    fn selection(&self, window: &mut Window) {
        let Self {
            scene,
            shown,
            palette,
            ..
        } = *self;
        for id in &shown.selected {
            if let Some(world) = scene.rects.get(id) {
                let r = self.on_screen(*world).inflate(3.0);
                self.outline(r, 6.0, 1.5, palette.accent, window);
            }
        }
    }

    /// The one chosen node's handles and ports.
    fn handles(&self, window: &mut Window) {
        let Self {
            scene,
            shown,
            palette,
            origin,
            ..
        } = *self;
        if let Some(world) = shown.handles.as_ref().and_then(|id| scene.rects.get(id)) {
            let r = self.on_screen(*world);
            for corner in hit::Corner::ALL {
                let c = corner.at(&r);
                let handle = Rect::new(c.x - 4.0, c.y - 4.0, 8.0, 8.0);
                window.paint_quad(quad(
                    bounds_of(origin, handle),
                    px(2.0),
                    palette.background,
                    px(1.5),
                    palette.accent,
                    BorderStyle::Solid,
                ));
            }
            for p in hit::ports(&r, input::PORT_OUT) {
                let dot = Rect::new(p.x - 4.5, p.y - 4.5, 9.0, 9.0);
                window.paint_quad(quad(
                    bounds_of(origin, dot),
                    px(4.5),
                    palette.accent,
                    px(0.0),
                    transparent_black(),
                    BorderStyle::Solid,
                ));
            }
        }
    }

    fn guides(&self, window: &mut Window) {
        let Self {
            scene,
            camera,
            palette,
            origin,
            ..
        } = *self;
        for (a, z) in &scene.guides {
            let stroke = Stroke {
                color: palette.accent.opacity(0.8),
                width: 1.0,
                dash: None,
                radius: 0.0,
            };
            shapes::line(
                &[camera.to_screen(*a), camera.to_screen(*z)],
                stroke,
                Head::None,
                Head::None,
                origin,
                window,
            );
        }
    }

    fn pins(&self, window: &mut Window, cx: &mut App) {
        let pins = &self.shown.pins;
        if pins.is_empty() {
            return;
        }
        let on_screen = |id: &str| Some(self.on_screen(*self.scene.rects.get(id)?));
        let placed = pins::places(pins, on_screen, (self.screen.w, self.screen.h));
        let open = self.shown.open_pin.as_deref();
        pins::paint(pins, &placed, open, self.palette, self.origin, window, cx);
    }

    /// The gesture under way: an area, or an edge being drawn.
    fn gesture(&self, window: &mut Window) {
        let Self {
            scene,
            camera,
            palette,
            origin,
            ..
        } = *self;
        if let Some(area) = scene.marquee.or(scene.creating) {
            let r = self.on_screen(area);
            window.paint_quad(quad(
                bounds_of(origin, r),
                px(2.0),
                palette.accent.opacity(0.08),
                px(1.0),
                palette.accent.opacity(0.7),
                BorderStyle::Solid,
            ));
        }
        if let Some((from, to, over)) = &scene.link {
            if let Some(target) = over.as_ref().and_then(|id| scene.rects.get(id)) {
                let r = self.on_screen(*target).inflate(3.0);
                self.outline(r, 6.0, 2.0, palette.accent, window);
            }
            let stroke = Stroke {
                color: palette.accent,
                width: 2.0,
                dash: Some((6.0, 4.0)),
                radius: 0.0,
            };
            shapes::line(
                &[camera.to_screen(*from), camera.to_screen(*to)],
                stroke,
                Head::None,
                Head::Arrow,
                origin,
                window,
            );
        }
    }
}
