//! Direct GPUI painter for [`moonframe_html::DisplayList`].
//!
//! Renders flat GPU-ready primitives (quads, gradients, borders, box shadows,
//! clips, in-memory BGRA images, and shaped text runs) with viewport culling
//! and text-selection highlighting.

use {
    super::measure::gpui_font,
    gpui_kit::{
        App, Background, BorderStyle as GpuiBorderStyle, Bounds, BoxShadow, ContentMask,
        Corners as GpuiCorners, Edges, Hsla, PaintQuad, RenderImage, Rgba, ShapedLine,
        SharedString, StrikethroughStyle, TextAlign, TextRun as GpuiTextRun, UnderlineStyle,
        Window, WindowTextSystem, fill, linear_color_stop, linear_gradient, point, px, quad, size,
        transparent_black,
    },
    moonframe_html::{
        BorderSide, BorderStyle, Borders, Color, Corners, DecodedImage, DisplayList, DrawCommand,
        GradientStop, ImageId, MAX_CLIP_DEPTH, Rect, TextRun,
    },
    std::{collections::HashMap, sync::Arc},
};

/// Active drag-selection endpoints in document coordinates.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectionRange {
    pub start: (f32, f32),
    pub end: (f32, f32),
}

/// GPU image cache owned by an `HtmlView` for the currently visible [`DisplayList`].
#[derive(Default)]
pub(crate) struct ImageTextureCache {
    textures: HashMap<ImageId, Arc<RenderImage>>,
    stale: Vec<Arc<RenderImage>>,
}

impl ImageTextureCache {
    /// Immediately detach all active textures so a newly loaded document (whose
    /// `ImageId`s restart from 1) can never reuse a previous message's textures.
    /// Detached textures are released on the next window paint via [`Self::flush_stale`].
    pub(crate) fn invalidate(&mut self) {
        self.stale
            .extend(self.textures.drain().map(|(_, image)| image));
    }

    pub(crate) fn flush_stale(&mut self, window: &mut Window, cx: &mut App) {
        for image in self.stale.drain(..) {
            cx.drop_image(image, Some(window));
        }
    }

    #[cfg(test)]
    pub(crate) fn active_len(&self) -> usize {
        self.textures.len()
    }

    pub(crate) fn clear(&mut self, window: Option<&mut Window>, cx: &mut App) {
        self.invalidate();
        if let Some(window) = window {
            self.flush_stale(window, cx);
        } else {
            self.stale.clear();
        }
    }

    pub(crate) fn get_or_upload(
        &mut self,
        id: ImageId,
        decoded: &DecodedImage,
    ) -> Option<Arc<RenderImage>> {
        if let Some(existing) = self.textures.get(&id) {
            return Some(Arc::clone(existing));
        }
        // GPUI's RenderImage expects BGRA byte order.
        let mut bgra = Vec::with_capacity(decoded.rgba.len());
        for pixel in decoded.rgba.as_chunks::<4>().0 {
            bgra.push(pixel[2]);
            bgra.push(pixel[1]);
            bgra.push(pixel[0]);
            bgra.push(pixel[3]);
        }
        let img = image::RgbaImage::from_raw(decoded.width, decoded.height, bgra)?;
        let render_image = Arc::new(RenderImage::new([image::Frame::new(img)]));
        self.textures.insert(id, Arc::clone(&render_image));
        Some(render_image)
    }
}

/// Paint `display_list` into `viewport_bounds` offset by `scroll_y` (document px scrolled down).
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_display_list(
    display_list: &DisplayList,
    viewport_bounds: Bounds<gpui_kit::Pixels>,
    scroll_y: f32,
    selection: Option<SelectionRange>,
    selection_color: Hsla,
    textures: &mut ImageTextureCache,
    window: &mut Window,
    cx: &mut App,
) {
    let origin_x = f32::from(viewport_bounds.origin.x);
    let origin_y = f32::from(viewport_bounds.origin.y) - scroll_y;
    let viewport_h = f32::from(viewport_bounds.size.height);
    let cull_min_y = scroll_y - 64.0;
    let cull_max_y = scroll_y + viewport_h + 64.0;

    textures.flush_stale(window, cx);

    let mut ctx = PaintContext {
        display_list,
        origin_x,
        origin_y,
        cull_min_y,
        cull_max_y,
        selection,
        selection_color,
        textures,
        opacity_stack: vec![1.0],
    };

    window.with_content_mask(
        Some(ContentMask {
            bounds: viewport_bounds,
        }),
        |window| {
            let mut idx = 0;
            paint_slice(&mut ctx, &mut idx, viewport_bounds, 0, window, cx);
        },
    );
}

struct PaintContext<'a> {
    display_list: &'a DisplayList,
    origin_x: f32,
    origin_y: f32,
    cull_min_y: f32,
    cull_max_y: f32,
    selection: Option<SelectionRange>,
    selection_color: Hsla,
    textures: &'a mut ImageTextureCache,
    opacity_stack: Vec<f32>,
}

impl PaintContext<'_> {
    fn opacity(&self) -> f32 {
        self.opacity_stack.last().copied().unwrap_or(1.0)
    }

    fn to_bounds(&self, rect: Rect) -> Bounds<gpui_kit::Pixels> {
        Bounds::new(
            point(px(self.origin_x + rect.x), px(self.origin_y + rect.y)),
            size(px(rect.width.max(0.0)), px(rect.height.max(0.0))),
        )
    }

    fn visible(&self, rect: Rect) -> bool {
        rect.width > 0.0 && rect.height > 0.0 && rect.intersects_y(self.cull_min_y, self.cull_max_y)
    }

    fn color(&self, c: Color) -> Hsla {
        let mut rgba = Rgba {
            r: f32::from(c.r) / 255.0,
            g: f32::from(c.g) / 255.0,
            b: f32::from(c.b) / 255.0,
            a: (f32::from(c.a) / 255.0) * self.opacity(),
        };
        rgba.a = rgba.a.clamp(0.0, 1.0);
        rgba.into()
    }
}

fn paint_slice(
    ctx: &mut PaintContext<'_>,
    idx: &mut usize,
    active_clip: Bounds<gpui_kit::Pixels>,
    clip_depth: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let commands = &ctx.display_list.commands;
    let mut skipped_clips = 0usize;
    while *idx < commands.len() {
        let cmd = &commands[*idx];
        *idx += 1;
        match cmd {
            DrawCommand::PushClip { bounds, .. } => {
                if clip_depth >= MAX_CLIP_DEPTH || skipped_clips > 0 {
                    skipped_clips += 1;
                } else {
                    let next_clip = intersect_bounds(active_clip, ctx.to_bounds(*bounds));
                    window.with_content_mask(Some(ContentMask { bounds: next_clip }), |window| {
                        paint_slice(ctx, idx, next_clip, clip_depth + 1, window, cx);
                    });
                }
            },
            DrawCommand::PopClip => {
                if skipped_clips > 0 {
                    skipped_clips -= 1;
                } else {
                    return;
                }
            },
            DrawCommand::PushOpacity(alpha) => {
                let next = (ctx.opacity() * *alpha).clamp(0.0, 1.0);
                ctx.opacity_stack.push(next);
            },
            DrawCommand::PopOpacity => {
                if ctx.opacity_stack.len() > 1 {
                    ctx.opacity_stack.pop();
                }
            },
            DrawCommand::SolidRect {
                bounds,
                color,
                radii,
                is_root,
            } => {
                if *is_root {
                    // Root background fills the entire reader viewport, even below content.
                    let bg = ctx.color(*color);
                    window.paint_quad(fill(active_clip, bg));
                } else if ctx.visible(*bounds) {
                    window.paint_quad(quad(
                        ctx.to_bounds(*bounds),
                        to_corners(*radii),
                        ctx.color(*color),
                        px(0.0),
                        transparent_black(),
                        GpuiBorderStyle::Solid,
                    ));
                }
            },
            DrawCommand::LinearGradient {
                bounds,
                radii,
                angle_deg,
                stops,
            } => {
                if !ctx.visible(*bounds) || stops.is_empty() {
                    continue;
                }
                paint_linear_gradient(ctx, *bounds, *radii, *angle_deg, stops, window);
            },
            DrawCommand::BoxShadow {
                bounds,
                radii,
                offset_x,
                offset_y,
                blur,
                spread,
                color,
                inset,
            } => {
                let expanded = Rect::new(
                    bounds.x + *offset_x - *blur - *spread,
                    bounds.y + *offset_y - *blur - *spread,
                    bounds.width + (*blur + *spread) * 2.0,
                    bounds.height + (*blur + *spread) * 2.0,
                );
                if !ctx.visible(expanded) {
                    continue;
                }
                let shadow = BoxShadow {
                    color: ctx.color(*color),
                    offset: point(px(*offset_x), px(*offset_y)),
                    blur_radius: px(blur.max(0.0)),
                    spread_radius: px(*spread),
                    inset: *inset,
                };
                if *inset {
                    window
                        .paint_inset_shadows(ctx.to_bounds(*bounds), to_corners(*radii), &[shadow]);
                } else {
                    window
                        .paint_drop_shadows(ctx.to_bounds(*bounds), to_corners(*radii), &[shadow]);
                }
            },
            DrawCommand::Borders { bounds, borders } => {
                if ctx.visible(*bounds) {
                    paint_borders(ctx, *bounds, *borders, window);
                }
            },
            DrawCommand::Image {
                image_id,
                dest_bounds,
                clip_bounds,
                radii,
            } => {
                if !ctx.visible(*dest_bounds) {
                    continue;
                }
                let Some(decoded) = ctx.display_list.images.get(image_id) else {
                    continue;
                };
                let Some(render_image) = ctx.textures.get_or_upload(*image_id, decoded) else {
                    continue;
                };
                let dest = ctx.to_bounds(*dest_bounds);
                let img_clip = intersect_bounds(active_clip, ctx.to_bounds(*clip_bounds));
                window.with_content_mask(Some(ContentMask { bounds: img_clip }), |window| {
                    let _ =
                        window.paint_image(dest, dest, to_corners(*radii), render_image, 0, false);
                });
            },
            DrawCommand::Text(run) => {
                if ctx.visible(run.bounds) {
                    paint_text_run(ctx, run, window, cx);
                }
            },
        }
    }
}

/// Collapse redundant leading/trailing same-color endpoint stops that `litehtml`
/// pads at 0% and 100% (e.g. `linear-gradient(90deg, red 25%, blue 75%)`), since
/// GPUI's `linear_gradient` already extends the first/last stop color outward.
fn trim_padded_gradient_stops(stops: &[GradientStop]) -> &[GradientStop] {
    let mut start = 0usize;
    while start + 1 < stops.len() && stops[start].color == stops[start + 1].color {
        start += 1;
    }
    let mut end = stops.len();
    while end > start + 1 && stops[end - 1].color == stops[end - 2].color {
        end -= 1;
    }
    &stops[start..end]
}

fn paint_linear_gradient(
    ctx: &PaintContext<'_>,
    bounds: Rect,
    radii: Corners,
    angle_deg: f32,
    stops: &[GradientStop],
    window: &mut Window,
) {
    let trimmed = trim_padded_gradient_stops(stops);
    if trimmed.len() <= 2 {
        let first = trimmed[0];
        let last = trimmed[trimmed.len() - 1];
        let bg: Background = linear_gradient(
            angle_deg,
            linear_color_stop(ctx.color(first.color), first.offset),
            linear_color_stop(ctx.color(last.color), last.offset),
        );
        window.paint_quad(PaintQuad {
            bounds: ctx.to_bounds(bounds),
            corner_radii: to_corners(radii),
            background: bg,
            border_widths: Edges::default(),
            border_color: transparent_black(),
            border_style: GpuiBorderStyle::Solid,
        });
        return;
    }

    // Multi-stop fallback: split cardinal-axis gradients into contiguous 2-stop bands
    // clipped to the container bounds while preserving outer corner radii on edge bands.
    let norm = angle_deg.rem_euclid(360.0);
    let horizontal = (norm - 90.0).abs() < 1.0 || (norm - 270.0).abs() < 1.0;
    let vertical = norm < 1.0 || (norm - 180.0).abs() < 1.0 || (norm - 360.0).abs() < 1.0;
    if horizontal || vertical {
        let reverse = (norm - 270.0).abs() < 1.0 || norm < 1.0 || (norm - 360.0).abs() < 1.0;
        let clip_bounds = ctx.to_bounds(bounds);
        window.with_content_mask(
            Some(ContentMask {
                bounds: clip_bounds,
            }),
            |window| {
                for pair in stops.windows(2) {
                    let a = pair[0];
                    let b = pair[1];
                    let t0 = a.offset.clamp(0.0, 1.0);
                    let t1 = b.offset.clamp(t0, 1.0);
                    if (t1 - t0) <= f32::EPSILON {
                        continue;
                    }
                    let (p0, p1) = if reverse {
                        (1.0 - t1, 1.0 - t0)
                    } else {
                        (t0, t1)
                    };
                    let at_start = p0 <= f32::EPSILON;
                    let at_end = (1.0 - p1) <= f32::EPSILON;
                    let (band, band_radii) = if horizontal {
                        (
                            Rect::new(
                                bounds.x + bounds.width * p0,
                                bounds.y,
                                bounds.width * (p1 - p0),
                                bounds.height,
                            ),
                            Corners {
                                top_left: if at_start {
                                    radii.top_left
                                } else {
                                    0.0
                                },
                                bottom_left: if at_start {
                                    radii.bottom_left
                                } else {
                                    0.0
                                },
                                top_right: if at_end {
                                    radii.top_right
                                } else {
                                    0.0
                                },
                                bottom_right: if at_end {
                                    radii.bottom_right
                                } else {
                                    0.0
                                },
                            },
                        )
                    } else {
                        (
                            Rect::new(
                                bounds.x,
                                bounds.y + bounds.height * p0,
                                bounds.width,
                                bounds.height * (p1 - p0),
                            ),
                            Corners {
                                top_left: if at_start {
                                    radii.top_left
                                } else {
                                    0.0
                                },
                                top_right: if at_start {
                                    radii.top_right
                                } else {
                                    0.0
                                },
                                bottom_left: if at_end {
                                    radii.bottom_left
                                } else {
                                    0.0
                                },
                                bottom_right: if at_end {
                                    radii.bottom_right
                                } else {
                                    0.0
                                },
                            },
                        )
                    };
                    let bg: Background = linear_gradient(
                        angle_deg,
                        linear_color_stop(ctx.color(a.color), 0.0),
                        linear_color_stop(ctx.color(b.color), 1.0),
                    );
                    window.paint_quad(PaintQuad {
                        bounds: ctx.to_bounds(band),
                        corner_radii: to_corners(band_radii),
                        background: bg,
                        border_widths: Edges::default(),
                        border_color: transparent_black(),
                        border_style: GpuiBorderStyle::Solid,
                    });
                }
            },
        );
        return;
    }

    // Diagonal multi-stop fallback (sanitized emails are restricted to 2 stops).
    let first = stops[0];
    let last = stops[stops.len() - 1];
    let bg: Background = linear_gradient(
        angle_deg,
        linear_color_stop(ctx.color(first.color), first.offset),
        linear_color_stop(ctx.color(last.color), last.offset),
    );
    window.paint_quad(PaintQuad {
        bounds: ctx.to_bounds(bounds),
        corner_radii: to_corners(radii),
        background: bg,
        border_widths: Edges::default(),
        border_color: transparent_black(),
        border_style: GpuiBorderStyle::Solid,
    });
}

fn paint_borders(ctx: &PaintContext<'_>, rect: Rect, borders: Borders, window: &mut Window) {
    let sides = [borders.top, borders.right, borders.bottom, borders.left];
    let visible_colors: Vec<Color> = sides
        .iter()
        .filter(|s| s.is_visible())
        .map(|s| s.color)
        .collect();
    if visible_colors.is_empty() {
        return;
    }
    let uniform_color = visible_colors.iter().all(|c| *c == visible_colors[0]);
    let style = sides
        .iter()
        .find(|s| s.is_visible())
        .map(|s| to_border_style(s.style))
        .unwrap_or(GpuiBorderStyle::Solid);

    if uniform_color {
        window.paint_quad(PaintQuad {
            bounds: ctx.to_bounds(rect),
            corner_radii: to_corners(borders.radii),
            background: transparent_black().into(),
            border_widths: Edges {
                top: px(side_width(borders.top)),
                right: px(side_width(borders.right)),
                bottom: px(side_width(borders.bottom)),
                left: px(side_width(borders.left)),
            },
            border_color: ctx.color(visible_colors[0]),
            border_style: style,
        });
        return;
    }

    // Per-side fallback when edges have distinct colors.
    if borders.top.is_visible() {
        let strip = Rect::new(rect.x, rect.y, rect.width, borders.top.width);
        window.paint_quad(fill(ctx.to_bounds(strip), ctx.color(borders.top.color)));
    }
    if borders.bottom.is_visible() {
        let strip = Rect::new(
            rect.x,
            rect.bottom() - borders.bottom.width,
            rect.width,
            borders.bottom.width,
        );
        window.paint_quad(fill(ctx.to_bounds(strip), ctx.color(borders.bottom.color)));
    }
    if borders.left.is_visible() {
        let strip = Rect::new(rect.x, rect.y, borders.left.width, rect.height);
        window.paint_quad(fill(ctx.to_bounds(strip), ctx.color(borders.left.color)));
    }
    if borders.right.is_visible() {
        let strip = Rect::new(
            rect.right() - borders.right.width,
            rect.y,
            borders.right.width,
            rect.height,
        );
        window.paint_quad(fill(ctx.to_bounds(strip), ctx.color(borders.right.color)));
    }
}

fn shape_text_run(
    run: &TextRun,
    color: Hsla,
    deco_color: Hsla,
    text_system: &WindowTextSystem,
) -> Option<ShapedLine> {
    let clean: String;
    let slice = if run.text.contains('\n') {
        clean = run.text.replace('\n', " ");
        clean.as_str()
    } else {
        run.text.as_str()
    };
    if slice.is_empty() {
        return None;
    }
    let gpui_run = GpuiTextRun {
        len: slice.len(),
        font: gpui_font(&run.font),
        color,
        background_color: None,
        underline: run.font.underline.then_some(UnderlineStyle {
            thickness: px((run.font.size_px / 14.0).clamp(1.0, 2.0)),
            color: Some(deco_color),
            wavy: false,
        }),
        strikethrough: run.font.line_through.then_some(StrikethroughStyle {
            thickness: px((run.font.size_px / 14.0).clamp(1.0, 2.0)),
            color: Some(deco_color),
        }),
    };
    Some(text_system.shape_line(
        SharedString::from(slice.to_owned()),
        px(run.font.size_px.max(1.0)),
        &[gpui_run],
        None,
    ))
}

fn paint_text_run(ctx: &PaintContext<'_>, run: &TextRun, window: &mut Window, cx: &mut App) {
    let color = ctx.color(run.color);
    let deco_color = if run.font.decoration_color.is_transparent() {
        color
    } else {
        ctx.color(run.font.decoration_color)
    };
    let Some(shaped) = shape_text_run(run, color, deco_color, window.text_system()) else {
        return;
    };

    // Highlight text selection behind glyphs using the shaped line's exact character positions
    // so highlighted glyphs match copied text for proportional and RTL runs alike.
    if let Some(sel) = ctx.selection
        && let Some((_, _, hl_rect)) = selected_run_span(run, &shaped, sel)
    {
        window.paint_quad(fill(ctx.to_bounds(hl_rect), ctx.selection_color));
    }

    let origin = point(
        px(ctx.origin_x + run.bounds.x),
        px(ctx.origin_y + run.bounds.y),
    );
    let line_height = px(run.bounds.height.max(run.font.size_px));
    let _ = shaped.paint(origin, line_height, TextAlign::Left, None, window, cx);
}

/// Extract selected text using GPUI's shaped glyph positions (identical to selection painting).
pub(crate) fn extract_selected_text(
    display_list: &DisplayList,
    sel: SelectionRange,
    text_system: &WindowTextSystem,
) -> String {
    let ((_, start_y), (_, end_y)) = normalize_selection(sel);
    let mut out = String::new();
    let mut last_y: Option<f32> = None;
    let dummy_color: Hsla = transparent_black();
    for run in display_list.text_runs() {
        if run.bounds.bottom() < start_y || run.bounds.y > end_y {
            continue;
        }
        let Some(shaped) = shape_text_run(run, dummy_color, dummy_color, text_system) else {
            continue;
        };
        let Some((byte_start, byte_end, _)) = selected_run_span(run, &shaped, sel) else {
            continue;
        };
        let Some(slice) = shaped.text.get(byte_start..byte_end) else {
            continue;
        };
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

fn normalize_selection(sel: SelectionRange) -> ((f32, f32), (f32, f32)) {
    if sel.start.1 < sel.end.1 || (sel.start.1 == sel.end.1 && sel.start.0 <= sel.end.0) {
        (sel.start, sel.end)
    } else {
        (sel.end, sel.start)
    }
}

fn selected_run_span(
    run: &TextRun,
    shaped: &ShapedLine,
    sel: SelectionRange,
) -> Option<(usize, usize, Rect)> {
    let ((start_x, start_y), (end_x, end_y)) = normalize_selection(sel);
    if run.bounds.bottom() < start_y || run.bounds.y > end_y {
        return None;
    }
    let same_start = start_y >= run.bounds.y && start_y <= run.bounds.bottom();
    let same_end = end_y >= run.bounds.y && end_y <= run.bounds.bottom();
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
    let shaped_w = f32::from(shaped.width()).max(run.bounds.width).max(0.0);
    if sel_right <= run.bounds.x || sel_left >= run.bounds.x + shaped_w {
        return None;
    }
    if sel_left <= run.bounds.x && sel_right >= run.bounds.x + shaped_w {
        return Some((
            0,
            shaped.text.len(),
            Rect::new(run.bounds.x, run.bounds.y, shaped_w, run.bounds.height),
        ));
    }

    let local_left = (sel_left - run.bounds.x).clamp(0.0, shaped_w);
    let local_right = (sel_right - run.bounds.x).clamp(0.0, shaped_w);
    let idx_a = shaped.closest_index_for_x(px(local_left));
    let idx_b = shaped.closest_index_for_x(px(local_right));
    let mut byte_start = idx_a.min(idx_b).min(shaped.text.len());
    let mut byte_end = idx_a.max(idx_b).min(shaped.text.len());
    while byte_start > 0 && !shaped.text.is_char_boundary(byte_start) {
        byte_start -= 1;
    }
    while byte_end < shaped.text.len() && !shaped.text.is_char_boundary(byte_end) {
        byte_end += 1;
    }
    if byte_start >= byte_end {
        return None;
    }
    let xa = f32::from(shaped.x_for_index(byte_start));
    let xb = f32::from(shaped.x_for_index(byte_end));
    let hl_left = run.bounds.x + xa.min(xb);
    let hl_right = run.bounds.x + xa.max(xb);
    if hl_right <= hl_left {
        return None;
    }
    Some((
        byte_start,
        byte_end,
        Rect::new(hl_left, run.bounds.y, hl_right - hl_left, run.bounds.height),
    ))
}

fn side_width(side: BorderSide) -> f32 {
    if side.is_visible() {
        side.width
    } else {
        0.0
    }
}

fn to_border_style(style: BorderStyle) -> GpuiBorderStyle {
    match style {
        BorderStyle::Dashed | BorderStyle::Dotted => GpuiBorderStyle::Dashed,
        _ => GpuiBorderStyle::Solid,
    }
}

fn to_corners(c: Corners) -> GpuiCorners<gpui_kit::Pixels> {
    GpuiCorners {
        top_left: px(c.top_left.max(0.0)),
        top_right: px(c.top_right.max(0.0)),
        bottom_right: px(c.bottom_right.max(0.0)),
        bottom_left: px(c.bottom_left.max(0.0)),
    }
}

fn intersect_bounds(
    a: Bounds<gpui_kit::Pixels>,
    b: Bounds<gpui_kit::Pixels>,
) -> Bounds<gpui_kit::Pixels> {
    let left = a.left().max(b.left());
    let top = a.top().max(b.top());
    let right = a.right().min(b.right()).max(left);
    let bottom = a.bottom().min(b.bottom()).max(top);
    Bounds::new(point(left, top), size(right - left, bottom - top))
}

#[cfg(test)]
mod tests {
    use super::{Color, GradientStop, trim_padded_gradient_stops};

    #[test]
    fn trims_padded_endpoint_stops_so_two_color_gradients_keep_rounded_corners() {
        let red = Color::rgba(255, 0, 0, 255);
        let green = Color::rgba(0, 255, 0, 255);
        let blue = Color::rgba(0, 0, 255, 255);
        let padded_two = [
            GradientStop {
                color: red,
                offset: 0.0,
            },
            GradientStop {
                color: red,
                offset: 0.25,
            },
            GradientStop {
                color: blue,
                offset: 0.75,
            },
            GradientStop {
                color: blue,
                offset: 1.0,
            },
        ];
        let trimmed = trim_padded_gradient_stops(&padded_two);
        assert_eq!(trimmed.len(), 2);
        assert_eq!(trimmed[0].color, red);
        assert!((trimmed[0].offset - 0.25).abs() < f32::EPSILON);
        assert_eq!(trimmed[1].color, blue);
        assert!((trimmed[1].offset - 0.75).abs() < f32::EPSILON);

        let three = [
            GradientStop {
                color: red,
                offset: 0.0,
            },
            GradientStop {
                color: green,
                offset: 0.5,
            },
            GradientStop {
                color: blue,
                offset: 1.0,
            },
        ];
        assert_eq!(trim_padded_gradient_stops(&three).len(), 3);
    }
}
