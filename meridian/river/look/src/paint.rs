use {
    crate::{
        look::{Drawing, Error, inside},
        shape::{Align, Fill, Kind, Shape},
    },
    cosmic_text::{
        Align as TextAlign, Attrs, Buffer, Ellipsize, EllipsizeHeightLimit, Family, FontSystem,
        Metrics, Shaping, SwashCache, Weight, Wrap, fontdb,
    },
    std::{
        collections::{HashMap, HashSet},
        path::{Path, PathBuf},
        sync::Arc,
    },
    tiny_skia::{
        BlendMode, Color, FillRule, FilterQuality, GradientStop, IntSize, LinearGradient, Paint,
        Path as Outline, PathBuilder, Pattern, Pixmap, PixmapPaint, Point, PremultipliedColorU8,
        Rect, Shader, SpreadMode, Stroke, Transform,
    },
};

// Control point distance that makes a cubic follow a quarter circle.
const ARC: f32 = 0.552_284_8;
const MAX_IMAGE: u32 = 8_192;
// Cap decoded pictures kept in memory so a look cannot exhaust RAM.
pub const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_KNOWN_SIZES: usize = 4_096;

struct CachedImage {
    used: u64,
    stale: bool,
    map: Arc<Pixmap>,
}

struct ImageCache {
    entries: HashMap<PathBuf, HashMap<String, CachedImage>>,
    known_sizes: HashMap<PathBuf, HashMap<String, usize>>,
    known_count: usize,
    bytes: usize,
    limit: usize,
    clock: u64,
}

impl ImageCache {
    fn new(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            known_sizes: HashMap::new(),
            known_count: 0,
            bytes: 0,
            limit,
            clock: 0,
        }
    }

    fn get(&mut self, folder: &Path, src: &str) -> Option<(Arc<Pixmap>, bool)> {
        let entry = self.entries.get_mut(folder)?.get_mut(src)?;
        self.clock += 1;
        entry.used = self.clock;
        Some((Arc::clone(&entry.map), entry.stale))
    }

    fn known_size(&self, folder: &Path, src: &str) -> Option<usize> {
        self.known_sizes.get(folder)?.get(src).copied()
    }

    fn record_size(&mut self, folder: &Path, src: &str, size: usize) {
        let exists = self
            .known_sizes
            .get(folder)
            .is_some_and(|map| map.contains_key(src));
        if !exists {
            if self.known_count >= MAX_KNOWN_SIZES {
                self.known_sizes.clear();
                self.known_count = 0;
            }
            self.known_count += 1;
        }
        self.known_sizes
            .entry(folder.to_path_buf())
            .or_default()
            .insert(src.to_owned(), size);
    }

    fn exceeds_limit(&self, folder: &Path, names: &[String]) -> bool {
        let Some(folder_sizes) = self.known_sizes.get(folder) else {
            return false;
        };
        let mut seen = HashSet::with_capacity(names.len());
        let mut total: usize = 0;
        for name in names {
            if !seen.insert(name.as_str()) {
                continue;
            }
            if let Some(&size) = folder_sizes.get(name.as_str()) {
                total = total.saturating_add(size);
                if total > self.limit {
                    return true;
                }
            }
        }
        false
    }

    fn insert(&mut self, folder: &Path, src: &str, map: Arc<Pixmap>) -> bool {
        let size = map.data().len();
        self.record_size(folder, src, size);
        if size > self.limit {
            return false;
        }
        if let Some(folder_entries) = self.entries.get_mut(folder)
            && let Some(entry) = folder_entries.get_mut(src)
        {
            self.clock += 1;
            entry.used = self.clock;
            entry.stale = false;
            let same = entry.map.width() == map.width()
                && entry.map.height() == map.height()
                && entry.map.data() == map.data();
            if same {
                return false;
            }
            self.bytes -= entry.map.data().len();
            folder_entries.remove(src);
        }
        while self.bytes.saturating_add(size) > self.limit {
            let Some((victim_folder, victim_src)) = self
                .entries
                .iter()
                .flat_map(|(f, map)| map.iter().map(move |(s, e)| (f, s, e.used)))
                .min_by_key(|(_, _, used)| *used)
                .map(|(f, s, _)| (f.clone(), s.clone()))
            else {
                break;
            };
            if let Some(folder_entries) = self.entries.get_mut(&victim_folder) {
                if let Some(removed) = folder_entries.remove(&victim_src) {
                    self.bytes -= removed.map.data().len();
                }
                if folder_entries.is_empty() {
                    self.entries.remove(&victim_folder);
                }
            }
        }
        self.clock += 1;
        self.bytes += size;
        self.entries
            .entry(folder.to_path_buf())
            .or_default()
            .insert(src.to_owned(), CachedImage {
                used: self.clock,
                stale: false,
                map,
            });
        true
    }

    fn mark_stale(&mut self) {
        for folder_entries in self.entries.values_mut() {
            for entry in folder_entries.values_mut() {
                entry.stale = true;
            }
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.known_sizes.clear();
        self.known_count = 0;
        self.bytes = 0;
    }
}

/// Decode one picture inside a look's folder within `max_bytes` of decoded RGBA.
/// Safe to call off the UI thread.
pub fn decode_image_within(
    folder: &Path,
    src: &str,
    max_bytes: usize,
) -> Result<Arc<Pixmap>, Error> {
    let budget = max_bytes.min(MAX_IMAGE_BYTES);
    let path = inside(folder, src)?;
    let fail = |err: &dyn std::fmt::Display| Error::new(format!("{src}: {err}"));
    let mut reader = image::ImageReader::open(&path)
        .map_err(|err| fail(&err))?
        .with_guessed_format()
        .map_err(|err| fail(&err))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE);
    limits.max_image_height = Some(MAX_IMAGE);
    limits.max_alloc = Some(budget as u64);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|err| fail(&err))?;
    let bytes = (decoded.width() as usize)
        .saturating_mul(decoded.height() as usize)
        .saturating_mul(4);
    if bytes > budget {
        return Err(Error::new(format!("{src} is too large")));
    }
    let rgba = decoded.into_rgba8();
    let mut map = Pixmap::new(rgba.width(), rgba.height())
        .ok_or_else(|| Error::new(format!("{src} is empty")))?;
    for (to, from) in map.pixels_mut().iter_mut().zip(rgba.pixels()) {
        let [r, g, b, a] = from.0;
        *to = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Ok(Arc::new(map))
}

/// Decode one picture inside a look's folder. Safe to call off the UI thread.
pub fn decode_image(folder: &Path, src: &str) -> Result<Arc<Pixmap>, Error> {
    decode_image_within(folder, src, MAX_IMAGE_BYTES)
}

/// Result of a non-blocking `paint_cached` call.
pub struct Painted {
    pub picture: Pixmap,
    /// Image names absent from the cache (not drawn in `picture`).
    pub missing: Vec<String>,
    /// Image names drawn from stale cache entries that should refresh off-thread.
    pub stale: Vec<String>,
}

/// Draws shapes. Keep one: fonts, glyphs and pictures stay loaded.
pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
    images: ImageCache,
    spare: Vec<u8>,
    sans: String,
    mono: String,
}

fn rounded(shape: &Shape, radius: [f32; 4]) -> Option<Outline> {
    let (x, y, w, h) = (shape.x, shape.y, shape.width, shape.height);
    if radius == [0.0; 4] {
        return Some(PathBuilder::from_rect(Rect::from_xywh(x, y, w, h)?));
    }
    let most = w.min(h) / 2.0;
    let [tl, tr, br, bl] = radius.map(|r| r.min(most));
    let k = 1.0 - ARC;
    let mut p = PathBuilder::new();
    p.move_to(x + tl, y);
    p.line_to(x + w - tr, y);
    p.cubic_to(x + w - tr * k, y, x + w, y + tr * k, x + w, y + tr);
    p.line_to(x + w, y + h - br);
    p.cubic_to(
        x + w,
        y + h - br * k,
        x + w - br * k,
        y + h,
        x + w - br,
        y + h,
    );
    p.line_to(x + bl, y + h);
    p.cubic_to(x + bl * k, y + h, x, y + h - bl * k, x, y + h - bl);
    p.line_to(x, y + tl);
    p.cubic_to(x, y + tl * k, x + tl * k, y, x + tl, y);
    p.close();
    p.finish()
}

fn shader(fill: &Fill, shape: &Shape) -> Shader<'static> {
    match *fill {
        Fill::Solid(color) => Shader::SolidColor(color),
        Fill::Gradient { from, to, across } => {
            let start = Point::from_xy(shape.x, shape.y);
            let end = if across {
                Point::from_xy(shape.x + shape.width, shape.y)
            } else {
                Point::from_xy(shape.x, shape.y + shape.height)
            };
            let stops = vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)];
            LinearGradient::new(start, end, stops, SpreadMode::Pad, Transform::identity())
                .unwrap_or(Shader::SolidColor(from))
        },
    }
}

fn outline(map: &mut Pixmap, shape: &Shape, path: &Outline, closed: bool) {
    let mut paint = Paint::default();
    if closed && let Some(fill) = &shape.fill {
        paint.shader = shader(fill, shape);
        map.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
    }
    if let Some((color, width)) = shape.stroke
        && width > 0.0
    {
        paint.shader = Shader::SolidColor(color);
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        map.stroke_path(path, &paint, &stroke, Transform::identity(), None);
    }
}

/// Fade with the distance from a rounded rectangle. Cheap enough to redraw on resize.
fn shadow(map: &mut Pixmap, shape: &Shape, radius: f32, spread: f32) {
    let Some(Fill::Solid(color)) = shape.fill else {
        return;
    };
    let (w, h) = (map.width() as i32, map.height() as i32);
    let left = ((shape.x - spread).floor() as i32).clamp(0, w);
    let right = ((shape.x + shape.width + spread).ceil() as i32).clamp(0, w);
    let top = ((shape.y - spread).floor() as i32).clamp(0, h);
    let bottom = ((shape.y + shape.height + spread).ceil() as i32).clamp(0, h);
    let half = (shape.width / 2.0, shape.height / 2.0);
    let center = (shape.x + half.0, shape.y + half.1);
    let radius = radius.min(half.0).min(half.1);
    let pixels = map.pixels_mut();
    for y in top..bottom {
        let qy = (y as f32 + 0.5 - center.1).abs() - half.1 + radius;
        // Most of a shadow is one color under the window. Mix that only once.
        let mut last = None;
        for x in left..right {
            let qx = (x as f32 + 0.5 - center.0).abs() - half.0 + radius;
            let pixel = &mut pixels[(y * w + x) as usize];
            if qx <= 0.0 && qy <= 0.0 {
                let under = *pixel;
                match last {
                    Some((same, mixed)) if same == under => *pixel = mixed,
                    _ => {
                        over(pixel, color, color.alpha());
                        last = Some((under, *pixel));
                    },
                }
                continue;
            }
            let outside = qx.max(0.0).hypot(qy.max(0.0)) - radius;
            let fade = (1.0 - outside.max(0.0) / spread).max(0.0);
            let alpha = color.alpha() * fade * fade;
            if alpha > 0.0 {
                over(pixel, color, alpha);
            }
        }
    }
}

fn over(pixel: &mut PremultipliedColorU8, color: Color, alpha: f32) {
    let keep = 1.0 - alpha;
    let mix = |new: f32, old: u8| (new * alpha * 255.0 + f32::from(old) * keep).round() as u8;
    let a = mix(1.0, pixel.alpha());
    let (r, g, b) = (
        mix(color.red(), pixel.red()).min(a),
        mix(color.green(), pixel.green()).min(a),
        mix(color.blue(), pixel.blue()).min(a),
    );
    if let Some(mixed) = PremultipliedColorU8::from_rgba(r, g, b, a) {
        *pixel = mixed;
    }
}

impl Painter {
    /// `folders` are searched for fonts. The first of each list that exists is used.
    pub fn new(folders: &[&Path], sans: &[&str], mono: &[&str]) -> Self {
        let mut db = fontdb::Database::new();
        for folder in folders {
            db.load_fonts_dir(folder);
        }
        let pick = |names: &[&str]| {
            let found = names.iter().find(|name| {
                db.faces()
                    .any(|f| f.families.iter().any(|(family, _)| family == *name))
            });
            found
                .or(names.first())
                .map_or_else(String::new, |n| n.to_string())
        };
        let (sans, mono) = (pick(sans), pick(mono));
        Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            glyphs: SwashCache::new(),
            images: ImageCache::new(MAX_IMAGE_BYTES),
            spare: Vec::new(),
            sans,
            mono,
        }
    }

    /// Cap cached decoded images to `bytes`. Useful in tests.
    pub fn with_image_limit(mut self, bytes: usize) -> Self {
        self.images = ImageCache::new(bytes.min(MAX_IMAGE_BYTES));
        self
    }

    /// Total decoded image bytes currently held in the cache.
    pub fn cached_image_bytes(&self) -> usize {
        self.images.bytes
    }

    /// Give back a picture's memory. Fresh pages cost more than the painting.
    pub fn reuse(&mut self, pixels: Vec<u8>) {
        self.spare = pixels;
    }

    /// Forget pictures, for when a look's files change.
    pub fn clear(&mut self) {
        self.images.clear();
    }

    /// Keep cached pictures visible while a reload decodes replacements off-thread.
    pub fn mark_stale(&mut self) {
        self.images.mark_stale();
    }

    /// Store a pre-decoded picture in the bounded cache.
    /// Returns `true` when the picture is new or its pixels changed.
    pub fn insert_image(&mut self, folder: &Path, src: &str, image: Arc<Pixmap>) -> bool {
        self.images.insert(folder, src, image)
    }

    /// Maximum decoded image bytes kept in the cache.
    pub fn image_limit(&self) -> usize {
        self.images.limit
    }

    /// Last known decoded RGBA size in bytes for a picture, even if evicted.
    pub fn known_image_size(&self, folder: &Path, src: &str) -> Option<usize> {
        self.images.known_size(folder, src)
    }

    /// True if the combined known decoded sizes of `names` exceed the cache limit.
    pub fn images_exceed_limit(&self, folder: &Path, names: &[String]) -> bool {
        self.images.exceeds_limit(folder, names)
    }

    fn picture(&self, map: &mut Pixmap, shape: &Shape, image: &Pixmap, tile: bool) {
        let Some(rect) = Rect::from_xywh(shape.x, shape.y, shape.width, shape.height) else {
            return;
        };
        let size = (image.width() as f32, image.height() as f32);
        // Cover the area and keep the middle, as wallpapers do.
        let scale = if tile {
            1.0
        } else {
            (shape.width / size.0).max(shape.height / size.1)
        };
        let shift = if tile {
            (0.0, 0.0)
        } else {
            (
                (shape.width - size.0 * scale) / 2.0,
                (shape.height - size.1 * scale) / 2.0,
            )
        };
        let place =
            Transform::from_row(scale, 0.0, 0.0, scale, shape.x + shift.0, shape.y + shift.1);
        let quality = if scale == 1.0 {
            FilterQuality::Nearest
        } else {
            FilterQuality::Bilinear
        };
        let paint = Paint {
            shader: Pattern::new(image.as_ref(), SpreadMode::Repeat, quality, 1.0, place),
            anti_alias: false,
            ..Paint::default()
        };
        map.fill_rect(rect, &paint, Transform::identity(), None);
    }

    fn text(&mut self, map: &mut Pixmap, shape: &Shape) {
        // Without any font, a desktop with no text beats no desktop.
        if self.fonts.db().is_empty() {
            return;
        }
        let Kind::Text {
            text,
            size,
            bold,
            mono,
            align,
        } = &shape.kind
        else {
            return;
        };
        let Some(Fill::Solid(color)) = shape.fill else {
            return;
        };
        let line = size * 1.25;
        let family = if *mono {
            &self.mono
        } else {
            &self.sans
        };
        let weight = if *bold {
            Weight::BOLD
        } else {
            Weight::MEDIUM
        };
        let attrs = Attrs::new().family(Family::Name(family)).weight(weight);
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(*size, line));
        buffer.set_wrap(Wrap::None);
        if shape.width > 0.0 {
            buffer.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
            buffer.set_size(Some(shape.width), None);
        }
        let align = match align {
            Align::Left => TextAlign::Left,
            Align::Center => TextAlign::Center,
            Align::Right => TextAlign::Right,
        };
        // One line only: a window title can hold anything.
        let text: String = text
            .chars()
            .map(|c| {
                if c.is_control() {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        buffer.set_text(&text, &attrs, Shaping::Advanced, Some(align));
        // Center on the shape's height, or start at its top without one.
        let y = shape.y
            + if shape.height > 0.0 {
                (shape.height - line) / 2.0
            } else {
                0.0
            };
        let (left, top) = (shape.x.round() as i32, y.round() as i32);
        let (w, h) = (map.width() as i32, map.height() as i32);
        let ink = cosmic_text::Color::rgb(0, 0, 0);
        let pixels = map.pixels_mut();
        buffer.draw(&mut self.fonts, &mut self.glyphs, ink, |x, y, _, _, c| {
            let (x, y) = (x + left, y + top);
            if (0..w).contains(&x) && (0..h).contains(&y) && c.a() > 0 {
                let alpha = f32::from(c.a()) / 255.0 * color.alpha();
                over(&mut pixels[(y * w + x) as usize], color, alpha);
            }
        });
    }

    /// Paint onto a transparent picture, with the drawing moved by `origin`.
    pub fn paint(
        &mut self,
        folder: &Path,
        drawing: &Drawing,
        size: (i32, i32),
        origin: (i32, i32),
    ) -> Result<Pixmap, Error> {
        Ok(self
            .paint_inner(folder, drawing, size, origin, true)?
            .picture)
    }

    /// Paint using only already-cached pictures, never reading from disk.
    /// Reports missing pictures (not drawn) separately from stale cached ones.
    pub fn paint_cached(
        &mut self,
        folder: &Path,
        drawing: &Drawing,
        size: (i32, i32),
        origin: (i32, i32),
    ) -> Result<Painted, Error> {
        self.paint_inner(folder, drawing, size, origin, false)
    }

    fn paint_inner(
        &mut self,
        folder: &Path,
        drawing: &Drawing,
        (width, height): (i32, i32),
        origin: (i32, i32),
        blocking: bool,
    ) -> Result<Painted, Error> {
        if !blocking && self.images.exceeds_limit(folder, &drawing.image_names()) {
            return Err(Error::new(
                "drawing pictures exceed the memory limit".into(),
            ));
        }
        let size = |n: i32| u32::try_from(n).ok().filter(|n| *n <= MAX_IMAGE);
        let mut pixels = std::mem::take(&mut self.spare);
        pixels.clear();
        let mut map = size(width)
            .zip(size(height))
            .and_then(|(w, h)| {
                pixels.resize(w as usize * h as usize * 4, 0);
                Pixmap::from_vec(pixels, IntSize::from_wh(w, h)?)
            })
            .ok_or_else(|| Error::new(format!("cannot draw {width}x{height}")))?;
        let mut missing = Vec::new();
        let mut stale = Vec::new();
        let mut seen_missing = HashSet::new();
        let mut seen_stale = HashSet::new();
        for raw in &drawing.shapes {
            let mut shape = raw.clone();
            shape.x += origin.0 as f32;
            shape.y += origin.1 as f32;
            match &raw.kind {
                Kind::Rect { radius } => {
                    if let Some(path) = rounded(&shape, *radius) {
                        outline(&mut map, &shape, &path, true);
                    }
                },
                Kind::Ellipse => {
                    let path = Rect::from_xywh(shape.x, shape.y, shape.width, shape.height)
                        .and_then(PathBuilder::from_oval);
                    if let Some(path) = path {
                        outline(&mut map, &shape, &path, true);
                    }
                },
                Kind::Poly { points, open } => {
                    let mut p = PathBuilder::new();
                    for (i, (x, y)) in points.iter().enumerate() {
                        if i == 0 {
                            p.move_to(shape.x + x, shape.y + y);
                        } else {
                            p.line_to(shape.x + x, shape.y + y);
                        }
                    }
                    if !open {
                        p.close();
                    }
                    if let Some(path) = p.finish() {
                        outline(&mut map, &shape, &path, !open);
                    }
                },
                Kind::Text { .. } => self.text(&mut map, &shape),
                Kind::Image { src, tile } => {
                    if blocking {
                        let image = match self.images.get(folder, src) {
                            Some((image, false)) => image,
                            _ => {
                                let image = decode_image(folder, src)?;
                                self.images.insert(folder, src, Arc::clone(&image));
                                image
                            },
                        };
                        self.picture(&mut map, &shape, &image, *tile);
                    } else {
                        match self.images.get(folder, src) {
                            Some((image, false)) => self.picture(&mut map, &shape, &image, *tile),
                            Some((image, true)) => {
                                self.picture(&mut map, &shape, &image, *tile);
                                if seen_stale.insert(src.as_str()) {
                                    stale.push(src.clone());
                                }
                            },
                            None => {
                                if seen_missing.insert(src.as_str()) {
                                    missing.push(src.clone());
                                }
                            },
                        }
                    }
                },
                Kind::Shadow { radius, spread } => shadow(&mut map, &shape, *radius, *spread),
            }
        }
        Ok(Painted {
            picture: map,
            missing,
            stale,
        })
    }

    /// Place one picture over another, for previews.
    pub fn stamp(onto: &mut Pixmap, picture: &Pixmap, x: i32, y: i32) {
        let paint = PixmapPaint {
            blend_mode: BlendMode::SourceOver,
            ..PixmapPaint::default()
        };
        onto.draw_pixmap(x, y, picture.as_ref(), &paint, Transform::identity(), None);
    }
}
