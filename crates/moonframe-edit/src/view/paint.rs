//! One frame: the rows, the clips in them (waveforms in sound), a drag's
//! clips where it puts them, markers, the header column, the ruler, and
//! the playhead over all. Only what falls in view is painted.

use {
    super::{
        Peaks, TimelineView, Tool,
        input::{Gesture, Hit, Toggle, chips},
        layout::{Camera, HEADER, RULER, Rows, ruler_label, ruler_step, timecode},
        palette::Palette,
    },
    crate::{
        model::{Clip, Document, Track, TrackKind},
        ops::Edge,
    },
    gpui_kit::{component::ActiveTheme as _, *},
    std::{
        collections::{HashMap, HashSet},
        sync::Arc,
    },
};

/// Pixels below which a clip is a sliver, drawn merged with its
/// neighbours.
const SLIVER: f32 = 4.0;

/// What a frame needs from the view, owned so the paint closure can keep
/// it.
pub(crate) struct Shown {
    doc: Arc<Document>,
    rows: Rows,
    camera: Camera,
    playhead: f64,
    selected: Arc<HashSet<String>>,
    peaks: Arc<HashMap<String, Peaks>>,
    hover: Option<String>,
    /// Clips a drag is moving or trimming: where they would go, and where
    /// they are (track, index).
    preview: HashMap<String, (Spot, (usize, usize))>,
    blade: bool,
}

/// Where a clip is drawn.
#[derive(Clone, Copy)]
struct Spot {
    row: usize,
    start: f64,
    duration: f64,
}

impl Shown {
    pub(crate) fn of(view: &TimelineView) -> Self {
        let doc = view.doc.clone();
        let mut preview = HashMap::new();
        match &view.gesture {
            Some(Gesture::Move {
                primary,
                ids,
                delta,
                moved: true,
                row,
                ..
            }) => {
                // One pass over the edit, not a search for each clip: a
                // drag may hold thousands.
                let moving: HashSet<&str> = ids.iter().map(String::as_str).collect();
                for (t, track) in doc.tracks.iter().enumerate() {
                    for (i, c) in track.clips.iter().enumerate() {
                        if !moving.contains(c.id.as_str()) {
                            continue;
                        }
                        let spot = Spot {
                            row: if c.id == *primary {
                                *row
                            } else {
                                t
                            },
                            start: c.start + delta,
                            duration: c.duration,
                        };
                        preview.insert(c.id.clone(), (spot, (t, i)));
                    }
                }
            },
            Some(Gesture::Trim { id, edge, to, .. }) => {
                if let Some((_, c)) = doc.clip(id) {
                    let delta = match edge {
                        Edge::Start => to - c.start,
                        Edge::End => to - c.end(),
                    };
                    for linked in doc.linked(id) {
                        if let Some((r, i)) = doc.locate(&linked) {
                            let l = &doc.tracks[r].clips[i];
                            let (start, duration) = match edge {
                                Edge::Start => (l.start + delta, l.duration - delta),
                                Edge::End => (l.start, l.duration + delta),
                            };
                            let spot = Spot {
                                row: r,
                                start,
                                duration,
                            };
                            preview.insert(linked, (spot, (r, i)));
                        }
                    }
                }
            },
            _ => {},
        }
        let hover = match &view.hover {
            Some(Hit::Clip { id, .. }) => Some(id.clone()),
            _ => None,
        };
        Self {
            doc,
            rows: view.rows.clone(),
            camera: view.camera,
            playhead: view.playhead,
            selected: view.chosen.clone(),
            peaks: view.peaks.clone(),
            hover,
            preview,
            blade: view.tool == Tool::Blade,
        }
    }
}

fn rect(origin: Point<Pixels>, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(origin.x + px(x), origin.y + px(y)),
        size(px(w.max(0.0)), px(h.max(0.0))),
    )
}

pub(crate) fn paint(
    shown: &Shown,
    b: Bounds<Pixels>,
    palette: Palette,
    window: &mut Window,
    cx: &mut App,
) {
    let frame = Frame {
        shown,
        palette,
        origin: b.origin,
        width: f32::from(b.size.width),
        height: f32::from(b.size.height),
    };
    window.paint_quad(fill(b, palette.background));
    frame.lanes(window, cx);
    frame.headers(window, cx);
    frame.ruler(window, cx);
    frame.playhead(window);
}

/// What the layers of one frame all draw with. Each covers the ones before.
struct Frame<'a> {
    shown: &'a Shown,
    palette: Palette,
    origin: Point<Pixels>,
    width: f32,
    height: f32,
}

impl Frame<'_> {
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        rect(self.origin, x, y, w, h)
    }

    /// A row's top and height, when any of it is on screen.
    fn row(&self, row: usize) -> Option<(f32, f32)> {
        let top = self.shown.rows.screen_top(row, self.shown.camera.top);
        let h = self.shown.rows.heights[row];
        (top <= self.height && top + h >= RULER).then_some((top, h))
    }

    /// Rows and their clips, under the ruler and right of the headers.
    fn lanes(&self, window: &mut Window, cx: &mut App) {
        let bounds = self.rect(HEADER, RULER, self.width - HEADER, self.height - RULER);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.stripes(window);
            for (row, track) in self.shown.doc.tracks.iter().enumerate() {
                self.track(row, track, window, cx);
            }
            self.landings(window, cx);
            self.marker_lines(window, cx);
        });
    }

    fn stripes(&self, window: &mut Window) {
        let width = self.width - HEADER;
        for row in 0..self.shown.doc.tracks.len() {
            let Some((top, h)) = self.row(row) else {
                continue;
            };
            if row % 2 == 1 {
                window.paint_quad(fill(self.rect(HEADER, top, width, h), self.palette.stripe));
            }
            window.paint_quad(fill(
                self.rect(HEADER, top + h - 1.0, width, 1.0),
                self.palette.border.opacity(0.5),
            ));
        }
    }

    /// One track's clips. Those too narrow to read, touching one another,
    /// draw as one run: thousands of slivers cost one quad, not one each.
    fn track(&self, row: usize, track: &Track, window: &mut Window, cx: &mut App) {
        let (shown, cam) = (self.shown, self.shown.camera);
        let visible = (cam.t(HEADER), cam.t(self.width));
        let off = track.muted || track.hidden;
        let (fill, line, _) = self.palette.clip(track.kind, off);
        let slivers = Slivers {
            top: shown.rows.screen_top(row, cam.top) + 3.0,
            height: shown.rows.heights[row] - 6.0,
            fill,
            line,
        };
        let mut run: Option<Run> = None;
        for clip in &track.clips {
            let moving = shown.preview.contains_key(&clip.id);
            if (clip.end() < visible.0 || clip.start > visible.1) && !moving {
                continue;
            }
            let selected = shown.selected.contains(&clip.id);
            let (x0, x1) = (cam.x(clip.start), cam.x(clip.end()));
            if x1 - x0 < SLIVER && !moving {
                if let Some(run) = &mut run
                    && run.takes(x0, selected)
                {
                    run.x1 = x1.max(run.x1);
                    continue;
                }
                let next = Run { x0, x1, selected };
                self.slivers(&slivers, run.replace(next), window);
                continue;
            }
            self.slivers(&slivers, run.take(), window);
            let look = Look {
                selected,
                hover: shown.hover.as_deref() == Some(clip.id.as_str()) && !shown.blade,
                ghost: moving,
                off,
            };
            let spot = Spot {
                row,
                start: clip.start,
                duration: clip.duration,
            };
            self.clip(clip, track.kind, spot, look, window, cx);
        }
        self.slivers(&slivers, run, window);
    }

    fn slivers(&self, of: &Slivers, run: Option<Run>, window: &mut Window) {
        let Some(run) = run else {
            return;
        };
        let (border, border_w) = if run.selected {
            (self.palette.accent, 2.0)
        } else {
            (of.line.opacity(0.8), 1.0)
        };
        window.paint_quad(quad(
            self.rect(run.x0, of.top, (run.x1 - run.x0).max(1.0), of.height),
            px(2.0),
            of.fill,
            px(border_w),
            border,
            BorderStyle::Solid,
        ));
    }

    /// A drag's clips where they would land, over the rest.
    fn landings(&self, window: &mut Window, cx: &mut App) {
        let tracks = &self.shown.doc.tracks;
        for (spot, (t, i)) in self.shown.preview.values() {
            let Some(clip) = tracks.get(*t).and_then(|t| t.clips.get(*i)) else {
                continue;
            };
            let Some(kind) = tracks.get(spot.row).map(|t| t.kind) else {
                continue;
            };
            let look = Look {
                selected: true,
                hover: false,
                ghost: false,
                off: false,
            };
            self.clip(clip, kind, *spot, look, window, cx);
        }
    }

    fn marker_lines(&self, window: &mut Window, cx: &App) {
        for marker in &self.shown.doc.markers {
            let x = self.shown.camera.x(marker.at);
            let color = tone(marker.tone.as_deref(), self.palette, cx);
            window.paint_quad(fill(
                self.rect(x, RULER, 1.0, self.height - RULER),
                color.opacity(0.45),
            ));
        }
    }

    /// The column of track names, left of the lanes.
    fn headers(&self, window: &mut Window, cx: &mut App) {
        let bounds = self.rect(0.0, RULER, HEADER, self.height - RULER);
        window.paint_quad(fill(bounds, self.palette.header));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (row, track) in self.shown.doc.tracks.iter().enumerate() {
                if let Some((top, h)) = self.row(row) {
                    self.header(track, top, h, window, cx);
                }
            }
        });
        window.paint_quad(fill(
            self.rect(HEADER - 1.0, 0.0, 1.0, self.height),
            self.palette.border,
        ));
    }

    fn header(&self, track: &Track, top: f32, h: f32, window: &mut Window, cx: &mut App) {
        let palette = self.palette;
        let mid = top + h / 2.0;
        let id = Label {
            bold: true,
            mono: true,
            ..Label::new(10.0, mid, 11.0, 28.0, palette.quiet)
        };
        self.text(&track.id, id, window, cx);
        let name = if track.name.is_empty() {
            kind_name(track.kind)
        } else {
            &track.name
        };
        let label = Label::new(38.0, mid, 12.0, HEADER - 38.0 - 50.0, palette.text);
        self.text(name, label, window, cx);
        for (which, (x, y, w, hh)) in chips(top, h) {
            let (letter, on, color) = match which {
                Toggle::Off if track.kind == TrackKind::Audio => ("M", track.muted, palette.danger),
                Toggle::Off => ("H", track.hidden, palette.danger),
                Toggle::Lock => ("L", track.locked, palette.accent),
            };
            let (bg, ink) = if on {
                (color.opacity(0.85), palette.background)
            } else {
                (palette.border.opacity(0.6), palette.quiet)
            };
            window.paint_quad(plain(self.rect(x, y, w, hh), 4.0, bg));
            let label = Label {
                bold: true,
                ..Label::new(x + w / 2.0 - 3.5, y + hh / 2.0, 10.0, w, ink)
            };
            self.text(letter, label, window, cx);
        }
        window.paint_quad(fill(
            self.rect(0.0, top + h - 1.0, HEADER, 1.0),
            palette.border.opacity(0.5),
        ));
    }

    /// The time over the headers, and the ruler over the lanes.
    fn ruler(&self, window: &mut Window, cx: &mut App) {
        let palette = self.palette;
        window.paint_quad(fill(self.rect(0.0, 0.0, self.width, RULER), palette.header));
        window.paint_quad(fill(
            self.rect(0.0, RULER - 1.0, self.width, 1.0),
            palette.border,
        ));
        let time = Label {
            mono: true,
            ..Label::new(10.0, RULER / 2.0, 11.0, HEADER - 12.0, palette.playhead)
        };
        let words = timecode(self.shown.playhead, self.shown.doc.fps);
        self.text(&words, time, window, cx);
        let bounds = self.rect(HEADER, 0.0, self.width - HEADER, RULER);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.ticks(window, cx);
            self.marker_flags(window, cx);
        });
    }

    fn ticks(&self, window: &mut Window, cx: &mut App) {
        let (cam, fps) = (self.shown.camera, self.shown.doc.fps);
        let quiet = self.palette.quiet;
        let (step, minors) = ruler_step(cam.pps, fps);
        let first = (cam.left / step).floor() * step;
        let end = cam.t(self.width);
        if !first.is_finite() || !end.is_finite() {
            return;
        }
        // At most a tick per few pixels of the width, whatever the times.
        let ticks = ((end - first) / step).ceil().clamp(0.0, 2000.0) as u32 + 1;
        for n in 0..ticks {
            let t = first + step * f64::from(n);
            let x = cam.x(t);
            window.paint_quad(fill(
                self.rect(x, RULER - 9.0, 1.0, 8.0),
                quiet.opacity(0.7),
            ));
            let label = Label {
                mono: true,
                ..Label::new(x + 4.0, 9.0, 10.0, 80.0, quiet)
            };
            self.text(&ruler_label(t, step, fps), label, window, cx);
            for m in 1..minors {
                let mx = cam.x(t + step * f64::from(m) / f64::from(minors));
                window.paint_quad(fill(
                    self.rect(mx, RULER - 5.0, 1.0, 4.0),
                    quiet.opacity(0.4),
                ));
            }
        }
    }

    fn marker_flags(&self, window: &mut Window, cx: &mut App) {
        for marker in &self.shown.doc.markers {
            let x = self.shown.camera.x(marker.at);
            let color = tone(marker.tone.as_deref(), self.palette, cx);
            window.paint_quad(plain(
                self.rect(x - 4.0, RULER - 12.0, 9.0, 9.0),
                2.0,
                color,
            ));
            let label = Label {
                bold: true,
                ..Label::new(x + 8.0, RULER - 7.5, 10.0, 120.0, color)
            };
            self.text(&marker.label, label, window, cx);
        }
    }

    fn playhead(&self, window: &mut Window) {
        let x = self.shown.camera.x(self.shown.playhead);
        if x < HEADER - 1.0 || x > self.width + 1.0 {
            return;
        }
        let color = self.palette.playhead;
        window.paint_quad(fill(
            self.rect(x - 0.5, RULER - 2.0, 2.0, self.height - RULER + 2.0),
            color,
        ));
        window.paint_quad(plain(
            self.rect(x - 5.0, RULER - 10.0, 11.0, 9.0),
            2.0,
            color,
        ));
    }

    fn clip(
        &self,
        clip: &Clip,
        kind: TrackKind,
        spot: Spot,
        look: Look,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (shown, palette, cam) = (self.shown, self.palette, self.shown.camera);
        let top = shown.rows.screen_top(spot.row, cam.top) + 3.0;
        let h = shown.rows.heights[spot.row] - 6.0;
        let x0 = cam.x(spot.start);
        let x1 = cam.x(spot.start + spot.duration);
        let w = (x1 - x0).max(2.0);
        let (fill_c, line, ink) = palette.clip(kind, look.off);
        let alpha = if look.ghost {
            0.35
        } else {
            1.0
        };
        let (border, border_w) = if look.selected && !look.ghost {
            (palette.accent, 2.0)
        } else if look.hover {
            (line.opacity(1.0), 1.5)
        } else {
            (line.opacity(0.8 * alpha), 1.0)
        };
        window.paint_quad(quad(
            self.rect(x0, top, w, h),
            px(4.0),
            fill_c.opacity(fill_c.a * alpha),
            px(border_w),
            border,
            BorderStyle::Solid,
        ));
        if look.ghost || w < 8.0 {
            return;
        }
        let bounds = self.rect(x0 + 1.0, top + 1.0, w - 2.0, h - 2.0);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let media = clip.media.as_ref();
            if kind == TrackKind::Audio
                && let Some(peaks) = media.and_then(|m| shown.peaks.get(m))
                && peaks.rate > 0.0
                && !peaks.values.is_empty()
            {
                let wave = (x0, top + 14.0, w, h - 16.0);
                self.waveform(peaks, clip.source_in(), spot, wave, ink, window);
            }
            if w <= 24.0 {
                return;
            }
            // A media clip without a name of its own goes by its media's.
            let media_name = match clip.name {
                Some(_) => None,
                None => media
                    .and_then(|m| shown.doc.media.get(m))
                    .and_then(|m| m.name.as_deref()),
            };
            let mid = if kind == TrackKind::Audio {
                top + 9.0
            } else {
                top + h / 2.0
            };
            let left = x0.max(HEADER) + 6.0;
            let room = (w - 12.0).min(x1 - left - 4.0);
            self.text(
                media_name.unwrap_or_else(|| clip.label()),
                Label::new(left, mid, 11.0, room, palette.text),
                window,
                cx,
            );
        });
    }

    /// Bars of `peaks` over the clip, one per two pixels, each the loudest of
    /// what it covers.
    fn waveform(
        &self,
        peaks: &Peaks,
        source_in: f64,
        spot: Spot,
        (x0, top, w, h): (f32, f32, f32, f32),
        ink: Hsla,
        window: &mut Window,
    ) {
        let cam = self.shown.camera;
        let width = f32::from(window.viewport_size().width);
        let (start, end) = (spot.start, spot.start + spot.duration);
        let rate = f64::from(peaks.rate);
        let values = &peaks.values;
        let mid = top + h / 2.0;
        // Only the part on screen, a bar every two pixels.
        let mut x = x0.max(HEADER - 2.0);
        let right = (x0 + w).min(width);
        if !x.is_finite() || !right.is_finite() {
            return;
        }
        while x < right {
            let t0 = cam.t(x).max(start) - start + source_in;
            let t1 = cam.t(x + 2.0).min(end) - start + source_in;
            let (i0, i1) = (
                (t0 * rate) as usize,
                ((t1 * rate).ceil() as usize).max(((t0 * rate) as usize).saturating_add(1)),
            );
            let level = values
                .get(i0..i1.min(values.len()))
                .map_or(0.0, |s| s.iter().copied().fold(0.0, f32::max));
            let bar = (level.clamp(0.0, 1.0) * h).max(1.0);
            window.paint_quad(fill(self.rect(x, mid - bar / 2.0, 1.2, bar), ink));
            x += 2.0;
        }
    }

    /// `words` on one line, cut with an ellipsis to fit the label's room.
    fn text(&self, words: &str, label: Label, window: &mut Window, cx: &mut App) {
        let Label {
            left,
            mid,
            size,
            room,
            color,
            bold,
            mono,
        } = label;
        if words.is_empty() || room < 8.0 {
            return;
        }
        let theme = cx.theme();
        let mut f = font(if mono {
            theme.mono_font_family.clone()
        } else {
            theme.font_family.clone()
        });
        if bold {
            f.weight = FontWeight::MEDIUM;
        }
        let shape = |s: &str, window: &mut Window| {
            let run = TextRun {
                len: s.len(),
                font: f.clone(),
                color,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(s.to_owned().into(), px(size), &[run], None)
        };
        let mut line = shape(words, window);
        if f32::from(line.width) > room {
            let chars: Vec<char> = words.chars().collect();
            let (mut lo, mut hi) = (0, chars.len());
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                let cut: String = chars[..mid].iter().collect::<String>() + "…";
                if f32::from(shape(&cut, window).width) <= room {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            if lo == 0 {
                return;
            }
            let cut: String = chars[..lo].iter().collect::<String>() + "…";
            line = shape(&cut, window);
        }
        let height = size * 1.3;
        let _ = line.paint(
            point(
                self.origin.x + px(left),
                self.origin.y + px(mid - height / 2.0),
            ),
            px(height),
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

#[derive(Clone, Copy)]
struct Look {
    selected: bool,
    hover: bool,
    /// Where a moving clip was: drawn faint.
    ghost: bool,
    /// On a muted or hidden track.
    off: bool,
}

/// Touching clips too narrow to draw alone: all chosen, or none.
struct Run {
    x0: f32,
    x1: f32,
    selected: bool,
}

impl Run {
    fn takes(&self, x0: f32, selected: bool) -> bool {
        self.selected == selected && x0 >= self.x0 && x0 <= self.x1 + 1.0
    }
}

/// How a track's runs are drawn.
struct Slivers {
    top: f32,
    height: f32,
    fill: Hsla,
    line: Hsla,
}

/// Where words go and how they look: from `left`, centred on `mid`.
struct Label {
    left: f32,
    mid: f32,
    size: f32,
    room: f32,
    color: Hsla,
    bold: bool,
    mono: bool,
}

impl Label {
    fn new(left: f32, mid: f32, size: f32, room: f32, color: Hsla) -> Self {
        Self {
            left,
            mid,
            size,
            room,
            color,
            bold: false,
            mono: false,
        }
    }
}

/// A rounded box with no border.
fn plain(bounds: Bounds<Pixels>, radius: f32, color: Hsla) -> PaintQuad {
    quad(
        bounds,
        px(radius),
        color,
        px(0.0),
        transparent_black(),
        BorderStyle::Solid,
    )
}

fn kind_name(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "Video",
        TrackKind::Audio => "Audio",
        TrackKind::Title => "Titles",
        TrackKind::Caption => "Captions",
    }
}

fn tone(name: Option<&str>, palette: Palette, cx: &App) -> Hsla {
    let theme = cx.theme();
    match name {
        Some("success") => theme.success,
        Some("warning") => theme.warning,
        Some("danger") => theme.danger,
        Some("muted") => theme.muted_foreground,
        _ => palette.accent,
    }
}
