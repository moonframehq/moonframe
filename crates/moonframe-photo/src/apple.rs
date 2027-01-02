//! Core Image decoding and immutable linear P3 frames for the Metal viewer.
#![allow(unsafe_code, reason = "checked caller-owned Core Image buffers")]

use {
    super::{film::Space, process},
    half::f16,
    image::{Rgb, Rgb32FImage},
    moonframe_frames::{Format, Pattern, Writer},
    std::sync::atomic::{AtomicBool, Ordering},
};

unsafe extern "C" {
    fn photo_decode(
        bytes: *const u8,
        len: usize,
        raw: bool,
        shape: *mut u32,
        pixels: *mut u16,
    ) -> bool;
}

pub(super) fn decode(bytes: &[u8], raw: bool) -> Option<Rgb32FImage> {
    let mut shape = [0; 2];
    // SAFETY: first call only queries the two dimensions. The second checks
    // the same dimensions and writes 4 packed half floats per pixel.
    if !unsafe {
        photo_decode(
            bytes.as_ptr(),
            bytes.len(),
            raw,
            shape.as_mut_ptr(),
            std::ptr::null_mut(),
        )
    } {
        return None;
    }
    let [w, h] = shape;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 64_000_000 {
        return None;
    }
    let mut rgba = vec![0u16; (w * h * 4) as usize];
    if !unsafe {
        photo_decode(
            bytes.as_ptr(),
            bytes.len(),
            raw,
            shape.as_mut_ptr(),
            rgba.as_mut_ptr(),
        )
    } {
        return None;
    }
    Some(Rgb32FImage::from_fn(w, h, |x, y| {
        let i = ((h - 1 - y) * w + x) as usize * 4;
        let white = 1. - f16::from_bits(rgba[i + 3]).to_f32();
        Rgb(std::array::from_fn(|c| {
            f16::from_bits(rgba[i + c]).to_f32() + white
        }))
    }))
}

pub(super) struct Still {
    pub name: String,
    _writer: Writer,
}

impl Still {
    pub fn publish(image: &Rgb32FImage, space: Space) -> Option<Self> {
        let mut random = [0; 12];
        getrandom::fill(&mut random).ok()?;
        let name = format!(
            "mf-{}",
            random
                .iter()
                .map(|x| format!("{x:02x}"))
                .collect::<String>()
        );
        let mut bytes = Vec::with_capacity(image.len() / 3 * 8);
        for pixel in image.pixels() {
            for v in process::still_pixel(pixel.0, space).into_iter().chain([1.]) {
                bytes.extend_from_slice(&f16::from_f32(v).to_le_bytes());
            }
        }
        let mut writer = Writer::create(&name, 1, bytes.len()).ok()?;
        writer
            .write(
                image.width(),
                image.height(),
                Format::Rgba16Float,
                Pattern::default(),
                0,
                &bytes,
            )
            .ok()?;
        Some(Self {
            name,
            _writer: writer,
        })
    }
}

extern "C" fn cancelled(context: *const AtomicBool) -> bool {
    // SAFETY: photo_pick calls this synchronously on its calling thread.
    unsafe { (*context).load(Ordering::Acquire) }
}

pub(super) fn pick(
    camera: bool,
    root: &std::path::Path,
    stop: &AtomicBool,
) -> Result<tempfile::TempDir, String> {
    unsafe extern "C" {
        fn photo_pick(
            directory: *const std::ffi::c_char,
            camera: bool,
            context: *const AtomicBool,
            cancelled: extern "C" fn(*const AtomicBool) -> bool,
        ) -> i32;
    }
    let stage = tempfile::tempdir_in(root).map_err(|_| "Cannot stage the import.")?;
    let path = std::ffi::CString::new(stage.path().as_os_str().as_encoded_bytes())
        .map_err(|_| "Invalid staging path.")?;
    // SAFETY: the import worker owns the directory and string through picker completion.
    match unsafe { photo_pick(path.as_ptr(), camera, stop, cancelled) } {
        1 => Ok(stage),
        0 => Err("No photos selected.".into()),
        _ => Err("Could not import the selection. Check access and free space.".into()),
    }
}
