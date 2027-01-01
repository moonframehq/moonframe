//! A launcher's icon, drawn off the UI thread: a symbol in white on a colored
//! tile, or a picture cut to one.

use {
    gpui_kit::SvgRenderer,
    image::{ImageFormat, Rgba, RgbaImage, imageops},
};

/// The icon's side, in pixels: the largest macOS asks for.
const SIDE: u32 = 1024;
/// How round the tile's corners are, of its side.
const ROUND: f32 = 0.225;
/// How much of the tile the symbol takes.
const SYMBOL: f32 = 0.54;

/// The room around the tile: macOS draws its own icons smaller than their
/// canvas, and one that fills it looks too large beside them.
const fn margin() -> f32 {
    if cfg!(target_os = "macos") {
        100.
    } else {
        32.
    }
}

/// `svg` (an icon that draws in `currentColor`) in white on a tile of
/// `color`, as a PNG.
pub(crate) fn symbol(svg: &str, color: u32, renderer: &SvgRenderer) -> Result<Vec<u8>, String> {
    // GPUI's renderer doubles what it is asked for, to smooth it.
    let side = SIDE as f32 / 2.;
    let edge = margin() / 2.;
    let tile = side - 2. * edge;
    let size = tile * SYMBOL;
    let at = (side - size) / 2.;
    let drawing = nested(svg, at, size).ok_or("the icon is not an SVG")?;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{side}" height="{side}" viewBox="0 0 {side} {side}"><rect x="{edge}" y="{edge}" width="{tile}" height="{tile}" rx="{}" fill="#{color:06x}"/>{drawing}</svg>"##,
        tile * ROUND,
    );
    let drawn = renderer
        .render_single_frame(svg.as_bytes(), 1.0)
        .map_err(|error| error.to_string())?;
    let size = drawn.size(0);
    let mut pixels = drawn.as_bytes(0).ok_or("nothing drawn")?.to_vec();
    // GPUI keeps BGRA for the GPU; a PNG wants RGBA.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)
        .ok_or("the icon's size and pixels disagree")?;
    png(&image)
}

/// The SVG document `svg` as an element of another, `size` large at `at`, and
/// white.
fn nested(svg: &str, at: f32, size: f32) -> Option<String> {
    let svg = svg
        .get(svg.find("<svg")?..)?
        .replace("currentColor", "white");
    let (tag, rest) = svg.split_once('>')?;
    let mut tag = format!(" {}", tag.strip_prefix("<svg")?.replace(['\n', '\t'], " "));
    for name in [" width=\"", " height=\"", " x=\"", " y=\""] {
        if let Some(start) = tag.find(name) {
            let value = start + name.len();
            let end = value + tag.get(value..)?.find('"')? + 1;
            tag.replace_range(start..end, "");
        }
    }
    Some(format!(
        r#"<svg x="{at}" y="{at}" width="{size}" height="{size}"{tag}>{rest}"#
    ))
}

/// The picture in `bytes`, its middle cut to a tile, as a PNG.
pub(crate) fn picture(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let picture = image::load_from_memory(bytes)
        .map_err(|error| format!("cannot read the picture: {error}"))?
        .into_rgba8();
    let edge = margin() as u32;
    let tile = SIDE - 2 * edge;
    let short = picture.width().min(picture.height());
    let (x, y) = (
        (picture.width() - short) / 2,
        (picture.height() - short) / 2,
    );
    let cut = imageops::crop_imm(&picture, x, y, short, short).to_image();
    let mut cut = imageops::resize(&cut, tile, tile, imageops::FilterType::Lanczos3);
    for (x, y, pixel) in cut.enumerate_pixels_mut() {
        let Rgba([.., alpha]) = pixel;
        *alpha = (f32::from(*alpha) * inside(x, y, tile as f32)).round() as u8;
    }
    let mut icon = RgbaImage::new(SIDE, SIDE);
    imageops::replace(&mut icon, &cut, i64::from(edge), i64::from(edge));
    png(&icon)
}

/// How much of the pixel at `x`, `y` is inside a tile of `side` with round
/// corners.
fn inside(x: u32, y: u32, side: f32) -> f32 {
    let radius = side * ROUND;
    // How far into a corner's square it is, along each side.
    let into = |at: u32| {
        let at = at as f32 + 0.5;
        (radius - at).max(at - (side - radius)).max(0.)
    };
    (radius - into(x).hypot(into(y)) + 0.5).clamp(0., 1.)
}

fn png(image: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut encoded = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut encoded, ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(encoded.into_inner())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, gpui_kit::TestAppContext};

    fn read(png: &[u8]) -> RgbaImage {
        image::load_from_memory(png).unwrap().into_rgba8()
    }

    #[gpui_kit::test]
    fn a_symbol_is_white_on_its_tile(cx: &mut TestAppContext) {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="currentColor" stroke-width="2"><rect width="24" height="24"/></svg>"#;
        let renderer = cx.update(|cx| cx.svg_renderer());
        let icon = read(&symbol(svg, 0x00ea_580c, &renderer).unwrap());
        assert_eq!(icon.dimensions(), (SIDE, SIDE));
        let middle = SIDE / 2;
        assert_eq!(icon.get_pixel(middle, middle).0, [255, 255, 255, 255]);
        // Above the symbol, and outside the tile's corner.
        let above = margin() as u32 + 40;
        assert_eq!(icon.get_pixel(middle, above).0, [0xea, 0x58, 0x0c, 255]);
        assert_eq!(icon.get_pixel(1, 1).0[3], 0);
    }

    #[test]
    fn a_picture_is_cut_to_a_tile() {
        let mut wide = RgbaImage::from_pixel(300, 100, Rgba([255, 0, 0, 255]));
        for (x, _, pixel) in wide.enumerate_pixels_mut() {
            if (100..200).contains(&x) {
                *pixel = Rgba([0, 0, 255, 255]);
            }
        }
        let icon = read(&picture(&png(&wide).unwrap()).unwrap());
        assert_eq!(icon.dimensions(), (SIDE, SIDE));
        let middle = SIDE / 2;
        assert_eq!(icon.get_pixel(middle, middle).0, [0, 0, 255, 255]);
        let corner = margin() as u32 + 2;
        assert_eq!(icon.get_pixel(corner, corner).0[3], 0);
        assert!(picture(b"no picture").is_err());
    }
}
