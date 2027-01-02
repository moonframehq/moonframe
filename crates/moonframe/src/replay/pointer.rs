//! The pointer and its clicks, drawn over a picture of the window, which has
//! neither.

use image::{Rgba, RgbaImage};

/// The arrow's corners from its tip, in points.
const ARROW: [(f32, f32); 7] = [
    (0., 0.),
    (0., 16.),
    (3.8, 12.6),
    (6.3, 18.4),
    (9., 17.2),
    (6.5, 11.5),
    (11.5, 11.2),
];
const BLUE: [f32; 3] = [40., 120., 255.];

/// How far `x, y` is outside the arrow's outline; below 0 inside it.
fn outside((x, y): (f32, f32)) -> f32 {
    let (mut inside, mut nearest) = (false, f32::MAX);
    for (at, &(ax, ay)) in ARROW.iter().enumerate() {
        let (bx, by) = ARROW[(at + 1) % ARROW.len()];
        if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
            inside = !inside;
        }
        let (dx, dy) = (bx - ax, by - ay);
        let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
        let (nx, ny) = (ax + along * dx - x, ay + along * dy - y);
        nearest = nearest.min((nx * nx + ny * ny).sqrt());
    }
    if inside {
        -nearest
    } else {
        nearest
    }
}

fn blend(pixel: &mut Rgba<u8>, color: [f32; 3], alpha: f32) {
    for (channel, color) in pixel.0.iter_mut().zip(color) {
        *channel = (f32::from(*channel) * (1. - alpha) + color * alpha).round() as u8;
    }
}

/// Runs `f` on every pixel within `reach` points, with its place from the tip.
fn around(
    picture: &mut RgbaImage,
    (x, y): (f32, f32),
    scale: f32,
    reach: f32,
    mut f: impl FnMut(&mut Rgba<u8>, (f32, f32)),
) {
    let low = |at: f32| ((at - reach) * scale).max(0.) as u32;
    let high = |at: f32, most: u32| (((at + reach) * scale).max(0.) as u32).min(most);
    for row in low(y)..high(y, picture.height()) {
        for column in low(x)..high(x, picture.width()) {
            let from = (column as f32 / scale - x, row as f32 / scale - y);
            f(picture.get_pixel_mut(column, row), from);
        }
    }
}

/// Draws the pointer at `at`, in points. `clicked` is how far the ring of the
/// last click has grown, from 0 to 1.
pub(super) fn draw(picture: &mut RgbaImage, at: (f32, f32), scale: f32, clicked: Option<f32>) {
    if let Some(grown) = clicked {
        let (radius, fade) = (6. + 18. * grown, 0.8 * (1. - grown));
        around(picture, at, scale, 28., |pixel, (x, y)| {
            let far = ((x * x + y * y).sqrt() - radius).abs();
            blend(pixel, BLUE, (2. - far).clamp(0., 1.) * fade);
        });
    }
    around(picture, at, scale, 22., |pixel, from| {
        let far = outside(from);
        blend(pixel, [255.; 3], ((1.4 - far) * scale).clamp(0., 1.));
        blend(pixel, [0.; 3], (-far * scale).clamp(0., 1.));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_shows_at_its_tip_and_not_beyond_the_picture() {
        let mut picture = RgbaImage::from_pixel(60, 60, Rgba([200, 200, 200, 255]));
        draw(&mut picture, (10., 10.), 2., None);
        assert_eq!(picture.get_pixel(23, 35).0[0], 0);
        assert_eq!(picture.get_pixel(2, 2).0[0], 200);
        draw(&mut picture, (29., 29.), 2., Some(0.5));
        draw(&mut picture, (-90., 500.), 2., Some(0.5));
    }
}
