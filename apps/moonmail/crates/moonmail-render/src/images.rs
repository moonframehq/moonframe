//! Safe in-memory image decoding for `cid:` and `data:` email images.
//!
//! Security invariant: never performs network requests, filesystem reads, or
//! external resource resolution. Any `http://`, `https://`, `file://`, or
//! unmapped `cid:` source returns `None`, allowing `el_image` to render its
//! `alt` text fallback.

use {
    crate::types::{DecodedImage, ImageId},
    base64::{Engine as _, engine::general_purpose::STANDARD},
    std::{collections::HashMap, sync::Arc},
};

/// Upper bound on encoded image bytes accepted per image (8 MiB).
const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// Upper bound on decoded image dimensions to avoid OOM from decompression bombs.
const MAX_IMAGE_DIM: u32 = 4096;
/// Upper bound on total decoded RGBA bytes held per document (64 MiB).
const MAX_TOTAL_DECODED_BYTES: usize = 64 * 1024 * 1024;

/// Per-document in-memory image registry.
#[derive(Default)]
pub struct ImageStore {
    cid_map: Arc<HashMap<String, String>>,
    by_src: HashMap<String, Option<ImageId>>,
    by_id: HashMap<ImageId, DecodedImage>,
    next_id: u64,
    total_decoded_bytes: usize,
}

impl ImageStore {
    pub fn new(cid_map: Arc<HashMap<String, String>>) -> Self {
        Self {
            cid_map,
            by_src: HashMap::new(),
            by_id: HashMap::new(),
            next_id: 1,
            total_decoded_bytes: 0,
        }
    }

    /// Resolve and decode an image source strictly from memory (`cid:` or `data:image/*`).
    /// Returns `None` for blocked remote URLs, filesystem URLs, missing CIDs, or invalid data.
    pub fn resolve(&mut self, src: &str) -> Option<(ImageId, f32, f32)> {
        let trimmed = src.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(cached) = self.by_src.get(trimmed) {
            return (*cached).and_then(|id| {
                let img = self.by_id.get(&id)?;
                Some((id, img.width as f32, img.height as f32))
            });
        }
        let decoded = self.decode_source(trimmed);
        let id = decoded.map(|image| {
            let id = ImageId(self.next_id);
            self.next_id = self.next_id.saturating_add(1);
            self.total_decoded_bytes = self.total_decoded_bytes.saturating_add(image.rgba.len());
            self.by_id.insert(id, image);
            id
        });
        self.by_src.insert(trimmed.to_owned(), id);
        id.and_then(|id| {
            let img = self.by_id.get(&id)?;
            Some((id, img.width as f32, img.height as f32))
        })
    }

    pub fn size_of(&self, id: ImageId) -> Option<(f32, f32)> {
        self.by_id
            .get(&id)
            .map(|img| (img.width as f32, img.height as f32))
    }

    pub fn snapshot(&self) -> HashMap<ImageId, DecodedImage> {
        self.by_id.clone()
    }

    fn decode_source(&self, src: &str) -> Option<DecodedImage> {
        // Explicit CID lookup in the caller-supplied in-memory resource map.
        if let Some(rest) = strip_ascii_prefix(src, "cid:") {
            let decoded_cid = percent_encoding::percent_decode_str(rest)
                .decode_utf8()
                .ok()?;
            let key = decoded_cid.trim().trim_matches(|c| c == '<' || c == '>');
            let payload = self.cid_map.get(key).or_else(|| self.cid_map.get(rest))?;
            return self.decode_data_uri(payload);
        }
        // In-memory data URI (e.g., already re-encoded PNGs produced by page::sanitize_images).
        if strip_ascii_prefix(src, "data:").is_some() {
            return self.decode_data_uri(src);
        }
        // All remote (http/https) and local (file://) URLs are strictly refused.
        None
    }

    fn decode_data_uri(&self, uri: &str) -> Option<DecodedImage> {
        let rest = strip_ascii_prefix(uri.trim(), "data:")?;
        let (meta, payload) = rest.split_once(',')?;
        let meta_lower = meta.to_ascii_lowercase();
        if !meta_lower.starts_with("image/") || !meta_lower.ends_with(";base64") {
            return None;
        }
        // Reject SVG data URIs (we only raster-decode PNG/JPEG/GIF/WebP).
        if meta_lower.contains("svg") {
            return None;
        }
        if payload.len() > MAX_IMAGE_BYTES * 4 / 3 + 16 {
            return None;
        }
        let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
        let bytes = STANDARD.decode(cleaned.as_bytes()).ok()?;
        if bytes.len() > MAX_IMAGE_BYTES {
            return None;
        }
        // Inspect header dimensions and enforce strict decoder limits BEFORE decoding
        // pixel buffers so a tiny decompression bomb (e.g., 11585x11585 solid PNG)
        // cannot allocate ~512 MiB before being discarded.
        let remaining_budget = MAX_TOTAL_DECODED_BYTES.checked_sub(self.total_decoded_bytes)?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_IMAGE_DIM);
        limits.max_image_height = Some(MAX_IMAGE_DIM);
        limits.max_alloc = Some(remaining_budget as u64);

        let mut header_reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .ok()?;
        header_reader.limits(limits.clone());
        let (header_w, header_h) = header_reader.into_dimensions().ok()?;
        if header_w == 0 || header_h == 0 || header_w > MAX_IMAGE_DIM || header_h > MAX_IMAGE_DIM {
            return None;
        }
        let header_rgba_bytes = usize::try_from(header_w)
            .ok()?
            .checked_mul(usize::try_from(header_h).ok()?)?
            .checked_mul(4)?;
        if header_rgba_bytes > remaining_budget {
            return None;
        }

        let mut decoder = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .ok()?;
        decoder.limits(limits);
        let img = decoder.decode().ok()?;
        let (width, height) = (img.width(), img.height());
        if width == 0 || height == 0 || width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM {
            return None;
        }
        let rgba_bytes = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)?;
        if rgba_bytes > remaining_budget {
            return None;
        }
        let rgba = img.to_rgba8().into_raw();
        if rgba.len() > remaining_budget {
            return None;
        }
        Some(DecodedImage {
            width,
            height,
            rgba: Arc::from(rgba),
        })
    }
}

fn strip_ascii_prefix<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    let head = input.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &input[prefix.len()..])
}
