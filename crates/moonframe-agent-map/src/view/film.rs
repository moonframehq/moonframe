//! The days shown as a film to share: the same frames the view plays, over
//! its timeline and under a clock, each as SVG that any thread can draw.
//! It is made from a copy of what the view shows, so the view goes on.

use {
    super::{
        AgentMapView,
        curve::Curve,
        looks::Looks,
        scene::{self, Disc, Label, Lines},
        stage::{Ink, Stage},
    },
    crate::{
        layout::{self, Before},
        time,
    },
    gpui_kit::{App, Hsla, Rgba, SvgRenderer, SvgTextFont, component::ActiveTheme as _},
    std::{collections::HashMap, fmt::Write as _, sync::Arc},
};

/// Its size as it is laid out, and how many pixels each point has in the film.
const WIDE: f32 = 1280.0;
const HIGH: f32 = 720.0;
const SCALE: f32 = 1.5;
/// Pictures a second.
const RATE: usize = 60;
/// The longest it is, in seconds, with the end held for the last of them.
const LONGEST: f64 = 15.0;
const HELD: f64 = 1.0;
/// The height of the clock's line, and of the timeline.
const HEAD: f32 = 48.0;
const TRACK: f32 = 96.0;

pub struct Film {
    stage: Stage,
    ink: Ink,
    font: String,
    renderer: SvgRenderer,
    /// How wide the texts so far are, by their size and whether they are bold.
    widths: HashMap<(u32, bool), HashMap<String, f32>>,
    /// The next picture, and how many move.
    next: usize,
    moving: usize,
}

impl AgentMapView {
    /// The days it shows from their start, as it plays them now but in at
    /// most fifteen seconds. `names` says what sessions, projects and
    /// computers are called.
    pub fn film(&self, names: bool, cx: &App) -> Film {
        let mut stage = self.stage.clone();
        stage.nameless = !names;
        // What was looked for is not for others to see.
        if stage.find.take().is_some() {
            stage.bars = None;
        }
        let moving = seconds(stage.speed) * RATE as f64;
        Film {
            stage,
            ink: Ink::of(cx),
            font: families(&cx.theme().font_family),
            renderer: cx.svg_renderer(),
            widths: HashMap::new(),
            next: 0,
            moving: (moving.round() as usize).max(1),
        }
    }
}

/// How long the days take in the film, played at `speed`.
fn seconds(speed: f64) -> f64 {
    (time::PLAY / speed).min(LONGEST - HELD)
}

impl Film {
    /// Its width and height in pixels.
    pub fn size(&self) -> (usize, usize) {
        ((WIDE * SCALE) as usize, (HIGH * SCALE) as usize)
    }

    /// Pictures a second.
    pub fn rate(&self) -> usize {
        RATE
    }

    /// How many pictures it has.
    pub fn frames(&self) -> usize {
        self.moving + (HELD * RATE as f64) as usize
    }

    /// What draws its pictures.
    pub fn renderer(&self) -> SvgRenderer {
        self.renderer.clone()
    }

    /// Places everything for the film's shape, before the first picture.
    fn begin(&mut self) {
        let stage = &mut self.stage;
        let size = (WIDE, HIGH - HEAD - TRACK);
        let (board, since) = (Arc::clone(&stage.board), stage.since());
        let aspect = size.0 / size.1;
        let laid = layout::lay_out(&board, stage.group, since, aspect, &Before::default());
        stage.layout = Arc::new(laid);
        stage.from.clear();
        stage.eased = None;
        stage.hovered = None;
        stage.looks = Looks::default();
        // What it is played at once it is this short.
        stage.speed = time::PLAY * RATE as f64 / self.moving as f64;
        if let Some(camera) = stage.fitting(size) {
            stage.camera = camera;
        }
    }

    /// The next picture as SVG; none after the last.
    pub fn picture(&mut self) -> Option<String> {
        if self.next >= self.frames() {
            return None;
        }
        let first = self.next == 0;
        if first {
            self.begin();
        }
        let stage = &mut self.stage;
        let (start, end) = (stage.start(), stage.now());
        let part = self.next as f64 / self.moving as f64;
        self.next += 1;
        stage.playing = part < 1.0;
        let at = start + ((end - start) as f64 * part.min(1.0)) as i64;
        stage.at = Some(at);
        let moment = stage.moment();
        let since = 1.0 / RATE as f32;
        stage
            .looks
            .follow(&stage.board, moment, stage.playing, since, first);
        let mut map = scene::map(stage, (WIDE, HIGH - HEAD - TRACK), self.ink);
        stage.looks.name(std::mem::take(&mut map.named));
        let track = scene::track(stage, (WIDE, TRACK), self.ink);
        let working = (0..stage.board.agents.len())
            .filter(|agent| stage.looks.of(*agent).glow >= 0.5)
            .filter(|agent| stage.wanted(*agent))
            .count();

        let mut out = String::with_capacity(64 * 1024);
        let _ = write!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDE}" height="{HIGH}" viewBox="0 0 {WIDE} {HIGH}" font-family="{}"><rect width="100%" height="100%" {}/>"#,
            escape(&self.font),
            paint(self.ink.background),
        );
        let _ = write!(out, r#"<g transform="translate(0 {HEAD})">"#);
        discs(&map.circles, &mut out);
        for lines in &map.lines {
            strokes(lines, &mut out);
        }
        discs(&map.glows, &mut out);
        discs(&map.bubbles, &mut out);
        for label in &map.labels {
            self.write(label, &mut out);
        }
        let _ = write!(out, r#"</g><g transform="translate(0 {})">"#, HIGH - TRACK);
        let line = |out: &mut String, [x, y, wide, tall]: [f32; 4], color: Hsla| {
            let _ = write!(
                out,
                r#"<rect x="{x:.2}" y="{y:.2}" width="{wide:.2}" height="{tall:.2}" {}/>"#,
                paint(color)
            );
        };
        line(
            &mut out,
            [0.0, 0.0, WIDE, 1.0],
            self.ink.foreground.opacity(0.1),
        );
        for (bar, color) in &track.bars {
            line(&mut out, *bar, *color);
        }
        for label in &track.labels {
            self.write(label, &mut out);
        }
        line(
            &mut out,
            [track.head - 0.75, 6.0, 1.5, TRACK - 30.0],
            track.head_color,
        );
        let _ = write!(
            out,
            r#"<circle cx="{:.2}" cy="8" r="4" {}/></g>"#,
            track.head,
            paint(track.head_color)
        );
        let head = |text: String, x: f32, color: Hsla, bold: bool| Label {
            text: text.into(),
            x,
            y: HEAD / 2.0 + 2.0,
            size: 17.0,
            color,
            bold,
            centered: false,
            under: None,
            after: None,
        };
        let clock = head(time::clock(at), 20.0, self.ink.foreground, true);
        self.write(&clock, &mut out);
        let text = format!("{working} working");
        let left = WIDE - 20.0 - self.width(&text, 17.0, false);
        self.write(&head(text, left, self.ink.muted, false), &mut out);
        out.push_str("</svg>");
        Some(out)
    }

    fn width(&mut self, text: &str, size: f32, bold: bool) -> f32 {
        let (font, renderer) = (&self.font, &self.renderer);
        // Small text is set wider, so a width is good for its size only.
        let texts = self.widths.entry((size.to_bits(), bold)).or_default();
        if let Some(wide) = texts.get(text) {
            return *wide;
        }
        let font = SvgTextFont {
            family: font,
            size,
            weight: weight(bold),
            style: "normal",
        };
        let wide = renderer
            .measure_text_width(text, &font)
            .unwrap_or(text.chars().count() as f32 * 0.55 * size);
        texts.insert(text.to_owned(), wide);
        wide
    }

    fn write(&mut self, label: &Label, out: &mut String) {
        let wide = self.width(&label.text, label.size, label.bold);
        let left = if label.centered {
            label.x - wide / 2.0
        } else {
            label.x
        };
        if let Some(under) = label.under {
            let tall = label.size * 1.4 + 4.0;
            let _ = write!(
                out,
                r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{tall:.2}" rx="4" {}/>"#,
                left - 5.0,
                label.y - tall / 2.0,
                wide + 10.0,
                paint(under)
            );
        }
        let mut line = |text: &str, x: f32, color: Hsla| {
            let _ = write!(
                out,
                r#"<text xml:space="preserve" x="{x:.2}" y="{:.2}" font-size="{}" font-weight="{}" {}>{}</text>"#,
                // Its middle, where digits and small letters have theirs.
                label.y + label.size * 0.35,
                label.size,
                weight(label.bold),
                paint(color),
                escape(text)
            );
        };
        line(&label.text, left, label.color);
        if let Some((text, color)) = &label.after {
            line(text, left + wide, *color);
        }
    }
}

/// `picture` drawn at the film's `size`: its pixels, four bytes each in the
/// order blue, green, red and one unused, by rows from the top.
pub fn draw(
    picture: &str,
    (width, height): (usize, usize),
    renderer: &SvgRenderer,
) -> Result<Vec<u8>, String> {
    let size = gpui_kit::size(
        gpui_kit::DevicePixels(width as i32),
        gpui_kit::DevicePixels(height as i32),
    );
    let parsed = renderer
        .parse_svg(picture.as_bytes())
        .map_err(|error| error.to_string())?;
    let image = renderer
        .render_parsed(&parsed, gpui_kit::SvgSize::ExactSize(size))
        .map_err(|error| error.to_string())?;
    let pixels = image.as_bytes(0).ok_or("nothing drawn")?;
    Ok(pixels.to_vec())
}

/// `font` before those to use where it is not found: the app's own, a
/// private name no font file has, is `System Font` in them on a Mac.
fn families(font: &str) -> String {
    let named = font.replace('\'', "");
    format!("'{named}', 'System Font', 'Helvetica Neue', Arial, sans-serif")
}

fn weight(bold: bool) -> &'static str {
    if bold {
        "600"
    } else {
        "400"
    }
}

/// `color` as the attributes that fill a shape with it.
fn paint(color: Hsla) -> String {
    let Rgba { r, g, b, a } = color.into();
    let part = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    let hex = format!("#{:02x}{:02x}{:02x}", part(r), part(g), part(b));
    if a >= 1.0 {
        format!(r#"fill="{hex}""#)
    } else {
        format!(r#"fill="{hex}" fill-opacity="{a:.4}""#)
    }
}

fn discs(discs: &[Disc], out: &mut String) {
    for disc in discs {
        let Disc { x, y, r, .. } = disc;
        let _ = write!(
            out,
            r#"<circle cx="{x:.2}" cy="{y:.2}" r="{r:.2}" {}/>"#,
            paint(disc.fill)
        );
        if let Some((width, color)) = disc.edge {
            // On screen the edge is inside.
            let _ = write!(
                out,
                r#"<circle cx="{x:.2}" cy="{y:.2}" r="{:.2}" fill="none" stroke-width="{width}" {}/>"#,
                (r - width / 2.0).max(0.0),
                paint(color).replace("fill", "stroke")
            );
        }
    }
}

/// All of `lines` in one path, so where two cross is no brighter.
fn strokes(lines: &Lines, out: &mut String) {
    let _ = write!(
        out,
        r#"<path fill="none" stroke-width="{}" {} d=""#,
        lines.width,
        paint(lines.color).replace("fill", "stroke")
    );
    for Curve { from, to, bend } in &lines.lines {
        let _ = write!(out, "M{:.2} {:.2}", from[0], from[1]);
        let _ = match bend {
            Some([x, y]) => write!(out, "Q{x:.2} {y:.2} {:.2} {:.2}", to[0], to[1]),
            None => write!(out, "L{:.2} {:.2}", to[0], to[1]),
        };
    }
    out.push_str(r#""/>"#);
}

/// `text` inside XML, without what XML cannot hold.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| !c.is_control()) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\u{fffe}' | '\u{ffff}' => {},
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
#[path = "film_tests.rs"]
mod tests;
