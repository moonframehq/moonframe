//! A title's words as pixels: white, bold, in the lower part of the frame
//! over a soft shadow, on one line that shrinks to fit. Drawn by CoreText and
//! kept while the same title is asked for, so playing lays it over and over.

#[cfg(target_os = "macos")]
use {
    core_foundation::{
        attributed_string::CFMutableAttributedString,
        base::{CFRange, TCFType},
        string::CFString,
    },
    core_graphics::{
        base::kCGImageAlphaPremultipliedLast, color::CGColor, color_space::CGColorSpace,
        context::CGContext, geometry::CGSize,
    },
    core_text::{
        font::{self, kCTFontEmphasizedSystemFontType},
        line::CTLine,
        string_attributes::{kCTFontAttributeName, kCTForegroundColorAttributeName},
    },
};

#[cfg(target_os = "macos")]
/// The letters' size, where their line sits (from the bottom) and the most
/// they span, as shares of the frame.
const SIZE: f64 = 0.085;
#[cfg(target_os = "macos")]
const LINE: f64 = 0.12;
#[cfg(target_os = "macos")]
const SPAN: f64 = 0.88;
/// The most characters drawn.
#[cfg(target_os = "macos")]
const MOST: usize = 160;
/// The titles kept drawn.
const KEPT: usize = 4;

/// A frame of RGBA, its colours multiplied by their alpha.
type Pixels = Vec<u8>;

#[derive(Default)]
pub struct Titles {
    drawn: Vec<((String, u32, u32), Pixels)>,
}

impl Titles {
    /// `text` in a frame of `width` by `height`, clear around it.
    pub fn frame(&mut self, text: &str, width: u32, height: u32) -> &[u8] {
        let key = (text.to_owned(), width, height);
        if let Some(at) = self.drawn.iter().position(|(drawn, _)| *drawn == key) {
            let kept = self.drawn.remove(at);
            self.drawn.push(kept);
        } else {
            if self.drawn.len() >= KEPT {
                self.drawn.remove(0);
            }
            self.drawn.push((key, draw(text, width, height)));
        }
        self.drawn.last().map_or(&[], |(_, pixels)| pixels)
    }
}

#[cfg(target_os = "macos")]
fn line(words: &str, size: f64) -> CTLine {
    let font = font::new_ui_font_for_language(kCTFontEmphasizedSystemFontType, size, None);
    let mut string = CFMutableAttributedString::new();
    string.replace_str(&CFString::new(words), CFRange::init(0, 0));
    let all = CFRange::init(0, string.char_len());
    // SAFETY: the two keys are CoreText's own constants.
    #[allow(unsafe_code, reason = "CoreText's attribute names are extern statics")]
    unsafe {
        string.set_attribute(all, kCTFontAttributeName, &font);
        string.set_attribute(
            all,
            kCTForegroundColorAttributeName,
            &CGColor::rgb(1., 1., 1., 1.),
        );
    }
    CTLine::new_with_attributed_string(string.as_concrete_TypeRef())
}

#[cfg(target_os = "macos")]
fn draw(text: &str, width: u32, height: u32) -> Pixels {
    let words: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MOST)
        .collect();
    let (wide, tall) = (f64::from(width), f64::from(height));
    let mut context = CGContext::create_bitmap_context(
        None,
        width as usize,
        height as usize,
        8,
        width as usize * 4,
        &CGColorSpace::create_device_rgb(),
        kCGImageAlphaPremultipliedLast,
    );
    let mut size = tall * SIZE;
    let mut drawn = line(&words, size);
    let mut span = drawn.get_typographic_bounds().width;
    // More than once: the system's letters stand further apart when small.
    for _ in 0..6 {
        if span <= wide * SPAN {
            break;
        }
        size *= wide * SPAN / span;
        drawn = line(&words, size);
        span = drawn.get_typographic_bounds().width;
    }
    context.set_shadow_with_color(
        CGSize::new(0., -size * 0.04),
        size * 0.35,
        &CGColor::rgb(0., 0., 0., 0.75),
    );
    context.set_text_position((wide - span) / 2., tall * LINE);
    drawn.draw(&context);
    // Rows as the context has them: top first.
    let stride = context.bytes_per_row();
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for row in context.data().chunks(stride).take(height as usize) {
        pixels.extend_from_slice(&row[..width as usize * 4]);
    }
    pixels
}

/// Elsewhere titles are not drawn yet.
#[cfg(not(target_os = "macos"))]
fn draw(_: &str, width: u32, height: u32) -> Pixels {
    vec![0; width as usize * height as usize * 4]
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// The rows and columns that have ink.
    fn ink(pixels: &[u8], width: usize) -> (Vec<usize>, Vec<usize>) {
        let (mut rows, mut columns) = (Vec::new(), Vec::new());
        for (at, pixel) in pixels.chunks(4).enumerate() {
            if pixel[0] > 200 {
                rows.push(at / width);
                columns.push(at % width);
            }
        }
        rows.sort_unstable();
        columns.sort_unstable();
        (rows, columns)
    }

    #[test]
    fn a_title_sits_low_and_centred_and_a_long_one_shrinks() {
        let mut titles = Titles::default();
        for text in ["Rent or buy?", &"A very long title ".repeat(8)] {
            let (rows, columns) = ink(titles.frame(text, 640, 360), 640);
            assert!(rows[0] > 360 / 2 && rows[rows.len() - 1] < 350, "{text}");
            let (left, right) = (columns[0], columns[columns.len() - 1]);
            assert!(left > 25 && right < 615, "{text}: {left} to {right}");
            assert!(
                (left + right).abs_diff(640) < 24,
                "{text}: {left} to {right}"
            );
        }
        assert_eq!(titles.drawn.len(), 2);
        titles.frame("Rent or buy?", 640, 360);
        assert_eq!(titles.drawn.len(), 2, "drawn once");
    }
}
