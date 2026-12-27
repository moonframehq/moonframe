//! Puts a [`Scene`] on screen. Bubbles are quads, which the GPU draws in one
//! go; lines of one color are one path however many there are; and each layer
//! has one place in the order of things, so none is compared with the others.

use {
    super::{
        curve::Curve,
        scene::{Disc, Label, Lines, Scene, Track},
    },
    gpui_kit::{component::ActiveTheme as _, *},
};

pub(super) fn map(scene: &Scene, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let origin = bounds.origin;
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        discs(&scene.circles, origin, window);
        for lines in &scene.lines {
            strokes(lines, origin, window);
        }
        discs(&scene.glows, origin, window);
        discs(&scene.bubbles, origin, window);
        for label in &scene.labels {
            write(label, origin, window, cx);
        }
    });
}

pub(super) fn track(track: &Track, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let origin = bounds.origin;
    let at = |x: f32, y: f32| point(origin.x + px(x), origin.y + px(y));
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        window.paint_layer(|window| {
            for ([x, y, wide, tall], color) in &track.bars {
                let bar = Bounds::new(at(*x, *y), size(px(*wide), px(*tall)));
                window.paint_quad(fill(bar, *color));
            }
        });
        for label in &track.labels {
            write(label, origin, window, cx);
        }
        let tall = f32::from(bounds.size.height) - 30.0;
        let line = Bounds::new(at(track.head - 0.75, 6.0), size(px(1.5), px(tall)));
        window.paint_quad(fill(line, track.head_color));
        let knob = Bounds::new(at(track.head - 4.0, 4.0), size(px(8.0), px(8.0)));
        window.paint_quad(fill(knob, track.head_color).corner_radii(px(4.0)));
    });
}

fn discs(discs: &[Disc], origin: Point<Pixels>, window: &mut Window) {
    if discs.is_empty() {
        return;
    }
    window.paint_layer(|window| {
        for disc in discs {
            let corner = point(
                origin.x + px(disc.x - disc.r),
                origin.y + px(disc.y - disc.r),
            );
            let across = px(disc.r * 2.0);
            let mut quad =
                fill(Bounds::new(corner, size(across, across)), disc.fill).corner_radii(px(disc.r));
            if let Some((width, color)) = disc.edge {
                quad = quad.border_widths(px(width)).border_color(color);
            }
            window.paint_quad(quad);
        }
    });
}

/// All of `lines` as one filled path. Each goes around the same way, so where
/// two cross they add up rather than cancel.
fn strokes(lines: &Lines, origin: Point<Pixels>, window: &mut Window) {
    let rule = FillOptions {
        fill_rule: FillRule::NonZero,
    };
    let mut path = PathBuilder::fill().with_style(PathStyle::Fill(rule));
    let half = lines.width / 2.0;
    let at = |[x, y]: [f32; 2]| point(origin.x + px(x), origin.y + px(y));
    for Curve { from, to, bend } in &lines.lines {
        let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
        let long = dx.hypot(dy);
        if long < 0.5 {
            continue;
        }
        let (nx, ny) = (-dy / long * half, dx / long * half);
        let beside = |[x, y]: [f32; 2], by: f32| at([x + nx * by, y + ny * by]);
        path.move_to(beside(*from, 1.0));
        match bend {
            Some(bend) => path.curve_to(beside(*to, 1.0), beside(*bend, 1.0)),
            None => path.line_to(beside(*to, 1.0)),
        }
        path.line_to(beside(*to, -1.0));
        match bend {
            Some(bend) => path.curve_to(beside(*from, -1.0), beside(*bend, -1.0)),
            None => path.line_to(beside(*from, -1.0)),
        }
        path.close();
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, lines.color);
    }
}

fn write(label: &Label, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let mut font = font(cx.theme().font_family.clone());
    if label.bold {
        font.weight = FontWeight::SEMIBOLD;
    }
    let shape = |text: &SharedString, color: Hsla, window: &Window| {
        let run = TextRun {
            len: text.len(),
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let size = px(label.size);
        window
            .text_system()
            .shape_line(text.clone(), size, &[run], None)
    };
    let line = shape(&label.text, label.color, window);
    let tall = px(label.size * 1.4);
    let left = if label.centered {
        px(label.x) - line.width / 2.0
    } else {
        px(label.x)
    };
    let at = point(origin.x + left, origin.y + px(label.y) - tall / 2.0);
    if let Some(under) = label.under {
        let around = Bounds::new(
            point(at.x - px(5.0), at.y - px(2.0)),
            size(line.width + px(10.0), tall + px(4.0)),
        );
        window.paint_quad(fill(around, under).corner_radii(px(4.0)));
    }
    let _ = line.paint(at, tall, TextAlign::Left, None, window, cx);
    if let Some((text, color)) = &label.after {
        let next = point(at.x + line.width, at.y);
        let _ = shape(text, *color, window).paint(next, tall, TextAlign::Left, None, window, cx);
    }
}
