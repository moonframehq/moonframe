//! Tiled linear-light processing. Each output strip can read its neighbours
//! across both the strip and crop boundaries. No coordinates depend on tiles.
#![allow(
    unsafe_code,
    reason = "bounded buffers passed to the shared CPU/Metal kernel"
)]

use {
    super::film::{Paper, Recipe, Space, Stock},
    image::{Rgb32FImage, RgbImage},
    std::sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

#[repr(C)]
struct Settings {
    width: u32,
    rows: u32,
    first: u32,
    stride: u32,
    x0: u32,
    y0: u32,
    seed: u32,
    kind: u32,
    ev: f32,
    push: f32,
    contrast: f32,
    grain: f32,
    tungsten: f32,
    diffusion: f32,
    halo: f32,
    radius: f32,
    scale: f32,
}

type Profile = [f32; 2137];

fn unpack(data: &[u8; 2137 * 4]) -> Profile {
    std::array::from_fn(|i| f32::from_le_bytes(std::array::from_fn(|k| data[i * 4 + k])))
}

fn profile(recipe: Recipe) -> &'static Profile {
    static ENDURA: LazyLock<Profile> =
        LazyLock::new(|| unpack(include_bytes!("../profiles/endura.f32")));
    static CRYSTAL: LazyLock<Profile> =
        LazyLock::new(|| unpack(include_bytes!("../profiles/crystal.f32")));
    static CHROME: LazyLock<Profile> =
        LazyLock::new(|| unpack(include_bytes!("../profiles/chrome.f32")));
    static SILVER: LazyLock<Profile> =
        LazyLock::new(|| unpack(include_bytes!("../profiles/silver.f32")));
    match (recipe.stock, recipe.paper) {
        (Stock::Portra, Paper::Endura) => &ENDURA,
        (Stock::Portra, Paper::Crystal) => &CRYSTAL,
        (Stock::Velvia, _) => &CHROME,
        (Stock::TriX, _) => &SILVER,
    }
}

unsafe extern "C" {
    fn photo_cpu(src: *const f32, dst: *mut f32, s: &Settings, p: &Profile, count: u32);
    #[cfg(target_os = "macos")]
    fn photo_gpu(
        src: *const f32,
        dst: *mut f32,
        s: &Settings,
        p: &Profile,
        count: u32,
        program: *const u8,
        len: usize,
    ) -> bool;
}

pub(super) fn bounds(image: &Rgb32FImage, recipe: Recipe) -> [u32; 4] {
    let (w, h) = image.dimensions();
    let [x, y, a, b] = recipe.crop;
    let x = ((x * w as f32).round() as u32).min(w - 1);
    let y = ((y * h as f32).round() as u32).min(h - 1);
    [
        x,
        y,
        ((a * w as f32).round() as u32).clamp(1, w - x),
        ((b * h as f32).round() as u32).clamp(1, h - y),
    ]
}

pub(super) fn render(
    src: &Rgb32FImage,
    recipe: Recipe,
    cancel: &AtomicBool,
) -> Result<Rgb32FImage, String> {
    let recipe = recipe.validate()?;
    let [left, top, w, h] = bounds(src, recipe);
    let mut output = Rgb32FImage::new(w, h);
    let profile = profile(recipe);
    let edge = src.width().max(src.height()) as f32;
    let radius = (recipe.radius as f32 * edge / 36000.).max(1.);
    let margin = (radius * 2.).ceil() as u32;
    let strip = (512 * 1024 / w).clamp(16, 512);
    let row = w as usize * 3;
    for (i, chunk) in output.chunks_mut(strip as usize * row).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let start = top + i as u32 * strip;
        let rows = (chunk.len() / row) as u32;
        let first = start.saturating_sub(margin);
        let end = (start + rows + margin).min(src.height());
        let stride = src.width() as usize * 3;
        let input = &src.as_raw()[first as usize * stride..end as usize * stride];
        let settings = Settings {
            width: w,
            rows: end - first,
            first: start - first,
            stride: src.width(),
            x0: left,
            y0: first,
            seed: recipe.seed,
            kind: match recipe.stock {
                Stock::Portra => 0,
                Stock::Velvia => 1,
                Stock::TriX => 2,
            },
            ev: recipe.exposure.exp2(),
            push: recipe.push,
            contrast: 1. + recipe.contrast as f32 / 100.,
            grain: recipe.grain as f32 * 0.0015 * (1. + recipe.push * 0.08),
            tungsten: u8::from(recipe.tungsten) as f32,
            diffusion: recipe.diffusion as f32 / 100.,
            halo: recipe.halo as f32 / 100.,
            radius,
            scale: edge,
        };
        dispatch(input, chunk, settings, profile);
    }
    Ok(output)
}

fn dispatch(input: &[f32], output: &mut [f32], s: Settings, p: &Profile) {
    let count = (output.len() / 3) as u32;
    // SAFETY: the image owner supplies packed f32 triples. An output row
    // reads only within [0,stride) x [0,rows), including clamped blur taps.
    assert_eq!(input.len(), s.stride as usize * s.rows as usize * 3);
    assert!(s.x0 + s.width <= s.stride && s.first + count.div_ceil(s.width) <= s.rows);
    #[cfg(target_os = "macos")]
    {
        const PROGRAM: &str = concat!(
            include_str!("../native/process.h"),
            include_str!("../native/process.metal")
        );
        // SAFETY: all buffers above are borrowed through synchronous completion.
        if unsafe {
            photo_gpu(
                input.as_ptr(),
                output.as_mut_ptr(),
                &s,
                p,
                count,
                PROGRAM.as_ptr(),
                PROGRAM.len(),
            )
        } {
            return;
        }
    }
    cpu(input, output, s, p);
}

fn cpu(input: &[f32], output: &mut [f32], s: Settings, p: &Profile) {
    let count = (output.len() / 3) as u32;
    let rows = count / s.width;
    let parts = (count / 16000).clamp(1, 8);
    let size = rows.div_ceil(parts) * s.width * 3;
    std::thread::scope(|scope| {
        for (i, tile) in output.chunks_mut(size as usize).enumerate() {
            let part = Settings {
                first: s.first + i as u32 * rows.div_ceil(parts),
                ..s
            };
            let mut run = move || {
                // SAFETY: disjoint whole-row strips of the validated output.
                unsafe {
                    photo_cpu(
                        input.as_ptr(),
                        tile.as_mut_ptr(),
                        &part,
                        p,
                        (tile.len() / 3) as u32,
                    )
                };
            };
            if i == 0 && parts == 1 {
                run();
            } else {
                scope.spawn(run);
            }
        }
    });
}

pub(super) fn linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn p3([r, g, b]: [f32; 3]) -> [f32; 3] {
    [
        0.822462 * r + 0.177538 * g,
        0.033194 * r + 0.966806 * g,
        0.017083 * r + 0.072397 * g + 0.91052 * b,
    ]
}

/// Apply highlight compression once, in the chosen output gamut. The
/// display backend and PNG transfer function consume the same linear values.
fn output(pixel: [f32; 3], space: Space) -> [f32; 3] {
    let rgb = match space {
        Space::Srgb => pixel,
        Space::P3 => p3(pixel),
    };
    let peak = rgb[0].max(rgb[1]).max(rgb[2]);
    let y = (rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722).clamp(0., 1.);
    let factor = if peak > 1. {
        (1. - y) / (peak - y)
    } else {
        1.
    };
    rgb.map(|v| (y + (v - y) * factor).clamp(0., 1.))
}

/// The native viewer always uses a linear Display P3 surface.
#[cfg(any(target_os = "macos", test))]
pub(super) fn still_pixel(pixel: [f32; 3], space: Space) -> [f32; 3] {
    let mapped = output(pixel, space);
    match space {
        Space::Srgb => p3(mapped),
        Space::P3 => mapped,
    }
}

// Inverse of p3 for the sRGB-only JPEG viewer. Clip only at the final
// display conversion, without a second pass of highlight compression.
fn srgb([r, g, b]: [f32; 3]) -> [f32; 3] {
    [
        1.22494 * r - 0.22494 * g,
        -0.042057 * r + 1.042057 * g,
        -0.019638 * r - 0.078636 * g + 1.098274 * b,
    ]
}

fn transfer(rgb: [f32; 3]) -> [u8; 3] {
    static TRANSFER: LazyLock<[u8; 8193]> = LazyLock::new(|| {
        std::array::from_fn(|i| {
            let x = i as f32 / 8192.;
            let v = if x <= 0.0031308 {
                x * 12.92
            } else {
                1.055 * x.powf(1. / 2.4) - 0.055
            };
            (v * 255.).round() as u8
        })
    });
    rgb.map(|v| TRANSFER[(v.clamp(0., 1.) * 8192.).round() as usize])
}

pub(super) fn encode(src: &Rgb32FImage, space: Space) -> RgbImage {
    convert(src, |pixel| output(pixel, space))
}

pub(super) fn display(src: &Rgb32FImage, space: Space) -> RgbImage {
    match space {
        Space::Srgb => encode(src, space),
        Space::P3 => convert(src, |pixel| srgb(output(pixel, space))),
    }
}

fn convert(src: &Rgb32FImage, map: impl Fn([f32; 3]) -> [f32; 3]) -> RgbImage {
    let mut dst = RgbImage::new(src.width(), src.height());
    for (input, pixel) in src.pixels().zip(dst.pixels_mut()) {
        pixel.0 = transfer(map(input.0));
    }
    dst
}

pub(super) fn original(src: &Rgb32FImage, recipe: Recipe) -> RgbImage {
    let [left, top, w, h] = bounds(src, recipe);
    RgbImage::from_fn(w, h, |x, y| {
        image::Rgb(transfer(output(
            src.get_pixel(left + x, top + y).0,
            Space::Srgb,
        )))
    })
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn metal_matches_reference_without_grain() {
    const PROGRAM: &str = concat!(
        include_str!("../native/process.h"),
        include_str!("../native/process.metal")
    );
    let src: Vec<_> = (0..32 * 32 * 3).map(|i| (i % 251) as f32 / 180.).collect();
    let mut reference = vec![0.; src.len()];
    let mut gpu = vec![0.; src.len()];
    for (stock, kind) in [(Stock::Portra, 0), (Stock::Velvia, 1), (Stock::TriX, 2)] {
        let p = profile(Recipe {
            stock,
            ..Default::default()
        });
        let s = Settings {
            width: 32,
            rows: 32,
            first: 0,
            stride: 32,
            x0: 0,
            y0: 0,
            seed: 0,
            kind,
            ev: 1.,
            push: 0.3,
            contrast: 1.,
            grain: 0.,
            tungsten: 0.,
            diffusion: 0.2,
            halo: 0.3,
            radius: 1.,
            scale: 32.,
        };
        // SAFETY: src and gpu contain 32 whole rows of 32 RGB triples.
        assert!(unsafe {
            photo_gpu(
                src.as_ptr(),
                gpu.as_mut_ptr(),
                &s,
                p,
                1024,
                PROGRAM.as_ptr(),
                PROGRAM.len(),
            )
        });
        cpu(&src, &mut reference, s, p);
        for (a, b) in reference.iter().zip(&gpu) {
            assert!((a - b).abs() < 0.003);
        }
    }
}

#[test]
fn still_and_jpeg_use_the_selected_png_highlight_mapping() {
    for space in [Space::Srgb, Space::P3] {
        for patch in [[2.1, 0.21, 0.07], [0.1, 1.25, 0.05], [0.04, 0.19, 3.], [
            0.3, 0.5, 0.8,
        ]] {
            let sample = Rgb32FImage::from_pixel(1, 1, image::Rgb(patch));
            let png = encode(&sample, space)
                .get_pixel(0, 0)
                .0
                .map(|v| linear(f32::from(v) / 255.));
            let expected = match space {
                Space::Srgb => p3(png),
                Space::P3 => png,
            };
            let still = still_pixel(patch, space);
            assert!(still.iter().all(|v| (0.0..=1.).contains(v)));
            for (a, b) in still.into_iter().zip(expected) {
                assert!((a - b).abs() < 0.005);
            }
            let jpeg = display(&sample, space).get_pixel(0, 0).0;
            let expected = transfer(srgb(still));
            for (a, b) in jpeg.into_iter().zip(expected) {
                assert!(a.abs_diff(b) <= 1);
            }
        }
    }
}
