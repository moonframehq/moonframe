//! A screenshot of a guest, decoded to the size it is drawn at: a guest's
//! screen is often far larger than the box showing it, and a thumbnail kept
//! whole would cost its worker, the GPU upload and the memory of a full
//! screen each frame. The rows of the PNG are averaged into the smaller
//! picture as they are read, so the whole one is never held.

use {
    gpui_kit::RenderImage,
    std::{io::Cursor, sync::Arc},
};

/// The widest and tallest guest screen read, the most a GPU texture holds.
const MOST_SIDE: u32 = 16_384;
/// Fixed-point one, for how much of a source pixel falls in a drawn one.
const ONE: u32 = 1 << 8;
const CHANNELS: usize = 4;

/// A screenshot ready to draw.
pub(super) struct Decoded {
    pub(super) frame: Arc<RenderImage>,
    /// The guest's screen, in pixels, whatever the picture was shrunk to.
    pub(super) guest: (u32, u32),
}

/// The PNG `bytes` as GPUI draws pictures (BGRA), shrunk to what `fitted`
/// says of the guest's size, never enlarged.
pub(super) fn decode(
    bytes: &[u8],
    fitted: impl FnOnce((u32, u32)) -> (u32, u32),
) -> Result<Decoded, String> {
    let unreadable = |error: png::DecodingError| format!("unreadable screenshot: {error}");
    let mut reader = png::Decoder::new(Cursor::new(bytes))
        .read_info()
        .map_err(unreadable)?;
    let guest = reader.info().size();
    if guest.0 > MOST_SIDE || guest.1 > MOST_SIDE {
        return Err("the guest's screen is too large".to_owned());
    }
    let (width, height) = fitted(guest);
    let size = (width.clamp(1, guest.0), height.clamp(1, guest.1));
    let channels = match reader.output_color_type() {
        (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
        (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
        _ => 0,
    };
    let mut shrink;
    if channels == 0 || reader.info().interlaced {
        // No `sheprd` writes these: read whole, the plain way.
        let whole = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|error| format!("unreadable screenshot: {error}"))?
            .into_rgba8();
        shrink = Shrink::new(guest, size, CHANNELS);
        for row in whole.as_raw().chunks_exact(guest.0 as usize * CHANNELS) {
            shrink.row::<4>(row);
        }
    } else {
        shrink = Shrink::new(guest, size, channels);
        while let Some(row) = reader.next_row().map_err(unreadable)? {
            if channels == 3 {
                shrink.row::<3>(row.data());
            } else {
                shrink.row::<4>(row.data());
            }
        }
    }
    let pixels = image::RgbaImage::from_raw(size.0, size.1, shrink.pixels)
        .ok_or_else(|| "unreadable screenshot: rows are missing".to_owned())?;
    Ok(Decoded {
        frame: Arc::new(RenderImage::new([image::Frame::new(pixels)])),
        guest,
    })
}

/// Where each of `from` source rows falls among `to` drawn ones: the drawn
/// row it starts in, and how much of it is there, of [`ONE`]; the rest is in
/// the next.
fn spans(from: u32, to: u32) -> impl Iterator<Item = (usize, u32)> {
    let (from, to) = (u64::from(from), u64::from(to));
    (0..from).map(move |at| {
        // In units of 1/from of a drawn pixel, a source one is `to` wide.
        let start = at * to;
        let drawn = start / from;
        let inside = ((drawn + 1) * from - start).min(to);
        let share = (inside * u64::from(ONE) + to / 2) / to;
        (drawn as usize, share as u32)
    })
}

/// The source pixels a drawn column covers: `first`, by how much, all of
/// those up to `last`, and how much of `last`.
struct Column {
    first: usize,
    head: u32,
    last: usize,
    tail: u32,
}

fn columns(from: u32, to: u32) -> Vec<Column> {
    let mut columns: Vec<Column> = Vec::with_capacity(to as usize);
    let mut carried = None;
    for (source, (at, share)) in spans(from, to).enumerate() {
        if at == columns.len() {
            let (first, head) = carried.take().unwrap_or((source, share));
            columns.push(Column {
                first,
                head,
                last: first,
                tail: 0,
            });
        }
        let column = &mut columns[at];
        if source != column.first {
            (column.last, column.tail) = (source, share);
        }
        if share < ONE {
            carried = Some((source, ONE - share));
        }
    }
    columns
}

/// A picture being shrunk row by row, each drawn pixel the average of the
/// area it covers. Rows are summed down first, which is one plain loop over
/// their bytes, and across only once for each drawn row.
struct Shrink {
    across: Vec<Column>,
    down: std::vec::IntoIter<(usize, u32)>,
    same: bool,
    /// The source rows of the drawn one, summed, and what already falls in
    /// the next; then what each weighs.
    sums: Vec<u32>,
    next: Vec<u32>,
    weight: u32,
    next_weight: u32,
    row: usize,
    /// BGRA, a row at a time.
    pixels: Vec<u8>,
}

impl Shrink {
    fn new(from: (u32, u32), to: (u32, u32), channels: usize) -> Self {
        let samples = from.0 as usize * channels;
        Self {
            across: columns(from.0, to.0),
            down: spans(from.1, to.1).collect::<Vec<_>>().into_iter(),
            same: from == to,
            sums: vec![0; samples],
            next: vec![0; samples],
            weight: 0,
            next_weight: 0,
            row: 0,
            pixels: Vec::with_capacity(to.0 as usize * to.1 as usize * CHANNELS),
        }
    }

    /// Takes in the next source row, of `N` channels: RGB or RGBA.
    fn row<const N: usize>(&mut self, row: &[u8]) {
        if self.same {
            let (source, _) = row.as_chunks::<N>();
            self.pixels.extend(source.iter().flat_map(|pixel| {
                let alpha = pixel.get(3).copied().unwrap_or(u8::MAX);
                [pixel[2], pixel[1], pixel[0], alpha]
            }));
            return;
        }
        let Some((at, share)) = self.down.next() else {
            return;
        };
        if at != self.row {
            self.finish_row::<N>();
        }
        add(&mut self.sums, row, share);
        self.weight += share;
        if share < ONE {
            add(&mut self.next, row, ONE - share);
            self.next_weight += ONE - share;
        }
        if self.down.len() == 0 {
            self.finish_row::<N>();
        }
    }

    /// Writes the drawn row summed so far, and starts on the next.
    fn finish_row<const N: usize>(&mut self) {
        let (source, _) = self.sums.as_chunks::<N>();
        for column in &self.across {
            let mut sum =
                source[column.first].map(|value| u64::from(value) * u64::from(column.head));
            let mut width = column.head;
            if column.last > column.first {
                let mut whole = [0_u64; N];
                for pixel in &source[column.first + 1..column.last] {
                    for (whole, value) in whole.iter_mut().zip(pixel) {
                        *whole += u64::from(*value);
                    }
                }
                let last = &source[column.last];
                for ((sum, whole), last) in sum.iter_mut().zip(whole).zip(last) {
                    *sum += whole * u64::from(ONE) + u64::from(*last) * u64::from(column.tail);
                }
                width += ONE * (column.last - column.first - 1) as u32 + column.tail;
            }
            let weight = u64::from(width) * u64::from(self.weight);
            // One division for the pixel, then a product for each channel.
            let scale = 1. / weight.max(1) as f32;
            let value = sum.map(|sum| (sum as f32 * scale + 0.5) as u8);
            let alpha = value.get(3).copied().unwrap_or(u8::MAX);
            self.pixels
                .extend_from_slice(&[value[2], value[1], value[0], alpha]);
        }
        std::mem::swap(&mut self.sums, &mut self.next);
        self.next.fill(0);
        self.weight = std::mem::take(&mut self.next_weight);
        self.row += 1;
    }
}

/// Adds `share` of each byte of `row` to `sums`.
fn add(sums: &mut [u32], row: &[u8], share: u32) {
    for (sum, value) in sums.iter_mut().zip(row) {
        *sum += u32::from(*value) * share;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
mod tests {
    use {super::*, std::time::Instant};

    fn png(picture: impl Into<image::DynamicImage>) -> Vec<u8> {
        let mut png = Cursor::new(Vec::new());
        picture
            .into()
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        png.into_inner()
    }

    fn pixels(decoded: &Decoded) -> &[u8] {
        decoded.frame.as_bytes(0).unwrap()
    }

    #[test]
    fn a_png_decodes_to_bgra() {
        let rgba = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        let rgb = image::RgbImage::from_pixel(3, 2, image::Rgb([10, 20, 30]));
        let deep = image::ImageBuffer::from_pixel(3, 2, image::Rgb([2570_u16, 5140, 7710]));
        for bytes in [png(rgba), png(rgb), png(deep)] {
            let whole = decode(&bytes, |guest| guest).unwrap();
            assert_eq!(whole.guest, (3, 2));
            assert_eq!(pixels(&whole), [30, 20, 10, 255].repeat(6));
        }
        assert!(decode(b"not a png", |guest| guest).is_err());
    }

    #[test]
    fn a_smaller_picture_averages_what_each_pixel_covers() {
        // Four columns, two rows: black and white by turns, then all white.
        let picture = image::RgbImage::from_fn(4, 2, |x, y| {
            image::Rgb(
                [if y == 0 && x % 2 == 0 {
                    0
                } else {
                    255
                }; 3],
            )
        });
        let small = decode(&png(picture), |_| (2, 1)).unwrap();
        assert_eq!(small.guest, (4, 2));
        assert_eq!(pixels(&small), [191, 191, 191, 255].repeat(2));
    }

    #[test]
    fn an_even_color_stays_itself_at_any_size() {
        let bytes = png(image::RgbImage::from_pixel(
            97,
            61,
            image::Rgb([7, 130, 251]),
        ));
        for size in [(1, 1), (13, 8), (50, 31), (96, 60), (97, 30), (97, 61)] {
            let small = decode(&bytes, |_| size).unwrap();
            let count = (size.0 * size.1) as usize;
            assert_eq!(pixels(&small), [251, 130, 7, 255].repeat(count), "{size:?}");
        }
    }

    #[test]
    fn a_picture_is_never_enlarged_nor_empty() {
        let bytes = png(image::RgbImage::new(4, 2));
        let size = |fitted| {
            let size = decode(&bytes, |_| fitted).unwrap().frame.size(0);
            (size.width.0, size.height.0)
        };
        assert_eq!(size((40, 20)), (4, 2));
        assert_eq!(size((0, 0)), (1, 1));
    }

    #[test]
    fn a_cut_off_picture_is_refused() {
        let bytes = png(image::RgbImage::from_fn(64, 64, |x, y| {
            image::Rgb([(x * y) as u8, x as u8, y as u8])
        }));
        assert!(decode(&bytes[..bytes.len() / 2], |_| (8, 8)).is_err());
    }

    /// `just machinebench`: what a frame costs its worker at the sizes it is
    /// drawn at, on a busy desktop, or on the PNG `MACHINEBENCH_PNG` names.
    #[test]
    #[ignore = "a benchmark"]
    fn machinebench() {
        let bytes = std::env::var_os("MACHINEBENCH_PNG").map_or_else(
            || {
                png(image::RgbImage::from_fn(2560, 1600, |x, y| {
                    // Windows of text-like marks over a gradient.
                    let ink = (x / 3 * 7 + y / 5 * 13) % 11 < 4 && (y / 20) % 2 == 0;
                    let shade = (x * 160 / 2560 + y * 90 / 1600) as u8;
                    image::Rgb(if ink && x % 900 > 80 {
                        [32, 36, 44]
                    } else {
                        [shade, 200 - shade / 2, 240]
                    })
                }))
            },
            |path| std::fs::read(path).unwrap(),
        );
        for part in [1, 2, 4, 8] {
            let fitted = |guest: (u32, u32)| (guest.0 / part, guest.1 / part);
            let size = decode(&bytes, fitted).unwrap().frame.size(0);
            let (width, height) = (size.width.0, size.height.0);
            let mut times: Vec<_> = (0..40)
                .map(|_| {
                    let started = Instant::now();
                    std::hint::black_box(decode(&bytes, fitted).unwrap());
                    started.elapsed()
                })
                .collect();
            times.sort();
            println!(
                "{width}x{height}: median {:.2?}, p95 {:.2?}, {} KB kept and uploaded",
                times[20],
                times[38],
                width * height * 4 / 1000,
            );
        }
    }
}
