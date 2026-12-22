//! GPU-ready flat display primitives and rendering metadata.

use {
    crate::resources::{LoadPolicy, Resources},
    std::{collections::HashMap, sync::Arc},
};

/// Errors returned by the HTML layout engine.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("HTML document exceeded complexity limits: {0}")]
    LimitExceeded(#[from] crate::limits::HtmlLimitError),
    #[error("litehtml failed to parse document")]
    ParseFailed,
    #[error("layout worker stopped before returning a result")]
    WorkerStopped,
    #[error("could not spawn layout worker thread: {0}")]
    Spawn(#[from] std::io::Error),
}

/// Straight sRGBA 8-bit color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn is_transparent(self) -> bool {
        self.a == 0
    }
}

/// Axis-aligned rectangle in CSS pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }

    pub fn intersects_y(self, min_y: f32, max_y: f32) -> bool {
        self.bottom() >= min_y && self.y <= max_y
    }
}

/// Corner radii in CSS pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corners {
    pub top_left: f32,
    pub top_right: f32,
    pub bottom_right: f32,
    pub bottom_left: f32,
}

impl Corners {
    pub fn is_zero(self) -> bool {
        self.top_left <= 0.0
            && self.top_right <= 0.0
            && self.bottom_right <= 0.0
            && self.bottom_left <= 0.0
    }
}

/// Style of one CSS border edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BorderStyle {
    #[default]
    None,
    Hidden,
    Dotted,
    Dashed,
    Solid,
    Double,
}

impl BorderStyle {
    pub(crate) fn from_u8(code: u8) -> Self {
        match code {
            1 => Self::Hidden,
            2 => Self::Dotted,
            3 => Self::Dashed,
            4 => Self::Solid,
            5 => Self::Double,
            _ => Self::None,
        }
    }
}

/// One border edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BorderSide {
    pub width: f32,
    pub style: BorderStyle,
    pub color: Color,
}

impl BorderSide {
    pub fn is_visible(self) -> bool {
        self.width > 0.0
            && !matches!(self.style, BorderStyle::None | BorderStyle::Hidden)
            && !self.color.is_transparent()
    }
}

/// Four-sided border specification with corner radii.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Borders {
    pub top: BorderSide,
    pub right: BorderSide,
    pub bottom: BorderSide,
    pub left: BorderSide,
    pub radii: Corners,
}

/// Resolved font request passed between litehtml, the text measurer, and the painter.
#[derive(Clone, Debug, PartialEq)]
pub struct FontSpec {
    pub family: String,
    pub size_px: f32,
    pub weight: u16,
    pub italic: bool,
    pub underline: bool,
    pub line_through: bool,
    pub overline: bool,
    pub decoration_color: Color,
}

impl FontSpec {
    pub fn is_bold(&self) -> bool {
        self.weight >= 600
    }
}

/// One stop of a CSS linear gradient.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    pub offset: f32,
    pub color: Color,
}

/// Identifier of an in-memory decoded image inside a [`DisplayList`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageId(pub u64);

/// Decoded RGBA8 pixel buffer stored in memory.
#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    /// Tightly packed `width * height * 4` RGBA bytes.
    pub rgba: Arc<[u8]>,
}

/// One flat GPU-ready drawing command in painter's order.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawCommand {
    PushClip {
        bounds: Rect,
        radii: Corners,
    },
    PopClip,
    PushOpacity(f32),
    PopOpacity,
    SolidRect {
        bounds: Rect,
        color: Color,
        radii: Corners,
        is_root: bool,
    },
    LinearGradient {
        bounds: Rect,
        radii: Corners,
        angle_deg: f32,
        stops: Vec<GradientStop>,
    },
    Borders {
        bounds: Rect,
        borders: Borders,
    },
    BoxShadow {
        bounds: Rect,
        radii: Corners,
        offset_x: f32,
        offset_y: f32,
        blur: f32,
        spread: f32,
        color: Color,
        inset: bool,
    },
    Text(TextRun),
    Image {
        image_id: ImageId,
        dest_bounds: Rect,
        clip_bounds: Rect,
        radii: Corners,
    },
}

/// One positioned text run emitted by litehtml.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub bounds: Rect,
    pub text: String,
    pub font: FontSpec,
    pub color: Color,
    pub rtl: bool,
}

/// Clickable / hoverable hyperlink rectangle in document coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkHitRect {
    pub bounds: Rect,
    pub href: String,
}

/// Timing and cache-reuse telemetry for one layout pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutStats {
    pub reused_parse: bool,
    pub uses_viewport_units: bool,
    pub parse_us: u64,
    pub layout_us: u64,
    pub draw_us: u64,
}

/// Complete, immutable, thread-safe display list produced by `LayoutWorker`.
#[derive(Clone, Debug, Default)]
pub struct DisplayList {
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub content_width: f32,
    pub content_height: f32,
    pub root_background: Option<Color>,
    pub commands: Vec<DrawCommand>,
    pub images: HashMap<ImageId, DecodedImage>,
    pub links: Vec<LinkHitRect>,
    pub stats: LayoutStats,
}

impl DisplayList {
    /// Returns the first validated hyperlink whose hit-rect contains `(x, y)`.
    pub fn link_at(&self, x: f32, y: f32) -> Option<&str> {
        self.links
            .iter()
            .rev()
            .find(|link| link.bounds.contains(x, y))
            .map(|link| link.href.as_str())
    }

    /// Returns all text runs in painter's order.
    pub fn text_runs(&self) -> impl Iterator<Item = &TextRun> {
        self.commands.iter().filter_map(|cmd| match cmd {
            DrawCommand::Text(run) => Some(run),
            _ => None,
        })
    }

    /// Concatenated plain text of all rendered runs (useful for search/tests/selection).
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        let mut last_y: Option<f32> = None;
        for run in self.text_runs() {
            if let Some(prev_y) = last_y
                && (run.bounds.y - prev_y).abs() > run.font.size_px * 0.45
            {
                out.push('\n');
            }
            out.push_str(&run.text);
            last_y = Some(run.bounds.y);
        }
        out
    }

    /// Extract selected text between two document-space points `(ax, ay)` and `(bx, by)`.
    pub fn select_text(&self, ax: f32, ay: f32, bx: f32, by: f32) -> String {
        let ((start_x, start_y), (end_x, end_y)) = if ay < by || (ay == by && ax <= bx) {
            ((ax, ay), (bx, by))
        } else {
            ((bx, by), (ax, ay))
        };
        let mut out = String::new();
        let mut last_y: Option<f32> = None;
        for run in self.text_runs() {
            let line_top = run.bounds.y;
            let line_bottom = run.bounds.bottom();
            if line_bottom < start_y || line_top > end_y {
                continue;
            }
            let same_start = start_y >= line_top && start_y <= line_bottom;
            let same_end = end_y >= line_top && end_y <= line_bottom;
            let sel_left = if same_start {
                start_x
            } else {
                f32::NEG_INFINITY
            };
            let sel_right = if same_end {
                end_x
            } else {
                f32::INFINITY
            };
            if run.bounds.right() < sel_left || run.bounds.x > sel_right {
                continue;
            }
            let slice = slice_run_by_x(run, sel_left, sel_right);
            if slice.is_empty() {
                continue;
            }
            if let Some(prev_y) = last_y
                && (run.bounds.y - prev_y).abs() > run.font.size_px * 0.45
            {
                out.push('\n');
            }
            out.push_str(slice);
            last_y = Some(run.bounds.y);
        }
        out
    }
}

fn slice_run_by_x(run: &TextRun, sel_left: f32, sel_right: f32) -> &str {
    if run.text.is_empty() || run.bounds.width <= 0.0 {
        return "";
    }
    if sel_left <= run.bounds.x && sel_right >= run.bounds.right() {
        return &run.text;
    }
    let chars: Vec<(usize, char)> = run.text.char_indices().collect();
    if chars.is_empty() {
        return "";
    }
    let total = chars.len() as f32;
    let left_frac = ((sel_left - run.bounds.x) / run.bounds.width).clamp(0.0, 1.0);
    let right_frac = ((sel_right - run.bounds.x) / run.bounds.width).clamp(0.0, 1.0);
    let (start_frac, end_frac) = if run.rtl {
        (1.0 - right_frac, 1.0 - left_frac)
    } else {
        (left_frac, right_frac)
    };
    let start_idx = (start_frac * total).floor() as usize;
    let end_idx = (end_frac * total).ceil() as usize;
    let start_idx = start_idx.min(chars.len());
    let end_idx = end_idx.min(chars.len());
    if start_idx >= end_idx {
        return "";
    }
    let byte_start = chars[start_idx].0;
    let byte_end = if end_idx < chars.len() {
        chars[end_idx].0
    } else {
        run.text.len()
    };
    &run.text[byte_start..byte_end]
}

/// Which link schemes become [`LinkHitRect`]s; the rest draw as text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LinkSchemes {
    /// `http`, `https` and `mailto` only, for mail from strangers.
    #[default]
    Web,
    /// Those and an app's own schemes, such as `note:`, which the app
    /// handles itself; never active or local ones ([`BLOCKED_SCHEMES`]).
    App,
}

/// Schemes no link keeps under any [`LinkSchemes`]: they run script, name
/// local files or carry a document of their own.
pub const BLOCKED_SCHEMES: &[&str] = &["about", "blob", "data", "file", "javascript", "vbscript"];

/// Complete immutable input describing one HTML document to lay out.
///
/// Start from [`RenderInput::new`] and set the fields that differ; new
/// fields arrive with defaults, so code built this way keeps compiling.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RenderInput {
    pub html: Arc<str>,
    /// A stylesheet applied after the document's own (the host's look).
    pub user_css: Arc<str>,
    /// Default styles beneath the document's own, as a browser's are: any
    /// rule the document has wins over them (text colors for a dark view).
    pub default_css: Arc<str>,
    /// Images the document may name by URL, decoded strictly in memory.
    pub resources: Arc<Resources>,
    /// Which in-memory image sources may decode.
    pub policy: LoadPolicy,
    pub default_font_family: String,
    pub default_font_size: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub dark_mode: bool,
    /// Which links the document keeps.
    pub link_schemes: LinkSchemes,
}

impl RenderInput {
    /// `html` with no user or default stylesheet, no resources, the default
    /// [`LoadPolicy`], 16 px `sans-serif`, an 800 x 600 viewport, light mode
    /// and web links only.
    pub fn new(html: impl Into<Arc<str>>) -> Self {
        Self {
            html: html.into(),
            user_css: Arc::from(""),
            default_css: Arc::from(""),
            resources: Arc::default(),
            policy: LoadPolicy::default(),
            default_font_family: "sans-serif".into(),
            default_font_size: 16.0,
            viewport_width: 800.0,
            viewport_height: 600.0,
            dark_mode: false,
            link_schemes: LinkSchemes::Web,
        }
    }
}
