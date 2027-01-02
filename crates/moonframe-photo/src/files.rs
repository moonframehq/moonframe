//! File and memory limits are applied on the native provider worker.
use {
    super::{
        film::{Recipe, Space},
        process,
    },
    image::{
        DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, Rgb32FImage, RgbImage,
        codecs::jpeg::JpegEncoder,
    },
    moxcms::{ColorProfile, Layout},
    sha2::{Digest, Sha256},
    std::{
        fs::{self, File},
        io::{BufWriter, Cursor, Read, Write},
        path::Path,
    },
    tempfile::{Builder, NamedTempFile},
};

pub(super) fn read(path: &Path) -> Result<Vec<u8>, String> {
    if path.canonicalize().ok().as_deref() != Some(path) || !path.is_file() {
        return Err("Photo moved or offline. Choose its folder again.".into());
    }
    let file = File::open(path).map_err(|_| "Could not open the photo.")?;
    let meta = file.metadata().map_err(|_| "Could not read the photo.")?;
    if !meta.is_file() || meta.len() > 96 * 1024 * 1024 {
        return Err("Choose a regular file up to 96 MiB.".into());
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(meta.len() + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Can't read photo.")?;
    if data.len() as u64 != meta.len() {
        return Err("The photo changed during import.".into());
    }
    Ok(data)
}

pub(super) fn identity(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}

pub(super) fn supported(path: &Path) -> bool {
    let ext = extension(path);
    matches!(ext.as_str(), "jpg" | "png" | "jpeg")
        || cfg!(target_os = "macos")
            && matches!(
                ext.as_str(),
                "heic"
                    | "tif"
                    | "tiff"
                    | "dng"
                    | "raf"
                    | "cr2"
                    | "cr3"
                    | "arw"
                    | "nef"
                    | "rw2"
                    | "orf"
            )
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub(super) fn decode(data: &[u8], _path: &Path) -> Result<Rgb32FImage, String> {
    #[cfg(target_os = "macos")]
    if supported(_path) {
        let raw = !matches!(
            extension(_path).as_str(),
            "jpg" | "jpeg" | "png" | "heic" | "tif" | "tiff"
        );
        if let Some(image) = super::apple::decode(data, raw) {
            return Ok(image);
        }
    }
    portable(data)
}

pub(super) fn portable(data: &[u8]) -> Result<Rgb32FImage, String> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|_| "Could not identify the file.")?;
    if !matches!(reader.format(), Some(ImageFormat::Jpeg | ImageFormat::Png)) {
        return Err("Choose a JPEG or PNG photo.".into());
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(320 << 20);
    reader.limits(limits);
    let mut decoder = reader
        .into_decoder()
        .map_err(|_| "Invalid or oversized photo.")?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 36_000_000 {
        return Err("Choose a photo up to 36 megapixels.".into());
    }
    let icc = decoder
        .icc_profile()
        .map_err(|_| "Invalid colour profile.")?;
    let orientation = decoder
        .orientation()
        .map_err(|_| "Invalid image orientation.")?;
    let mut image =
        DynamicImage::from_decoder(decoder).map_err(|_| "Could not decode the photo.")?;
    image.apply_orientation(orientation);
    // ICC transforms take straight RGB. Blend over paper white only once
    // samples are in the linear working space.
    let alpha = image.color().has_alpha().then(|| {
        image
            .to_rgba32f()
            .pixels()
            .map(|p| p[3])
            .collect::<Vec<_>>()
    });
    let mut rgb = image.into_rgb32f();
    if let Some(icc) = icc {
        let profile = ColorProfile::new_from_slice(&icc).map_err(|_| "Invalid ICC profile.")?;
        let transform = profile
            .create_transform_f32(
                Layout::Rgb,
                &ColorProfile::new_srgb(),
                Layout::Rgb,
                Default::default(),
            )
            .map_err(|_| "Unsupported ICC profile.")?;
        let mut row = vec![0.; w as usize * 3];
        for line in rgb.chunks_exact_mut(row.len()) {
            transform
                .transform(line, &mut row)
                .map_err(|_| "ICC conversion failed.")?;
            line.copy_from_slice(&row);
        }
    }
    for v in rgb.as_mut() {
        *v = process::linear(*v);
    }
    if let Some(alpha) = alpha {
        for (pixel, a) in rgb.pixels_mut().zip(alpha) {
            pixel.0 = pixel.0.map(|v| 1. - (1. - v) * a);
        }
    }
    Ok(rgb)
}

#[cfg(test)]
pub(super) fn open(path: &Path) -> Result<RgbImage, String> {
    Ok(process::encode(&decode(&read(path)?, path)?, Space::Srgb))
}

type Sizes = std::collections::HashMap<std::path::PathBuf, (f32, f32)>;
static LIVE: std::sync::LazyLock<std::sync::Mutex<Sizes>> =
    std::sync::LazyLock::new(Default::default);

/// The worker owns the file and the authorization for exactly its lifetime.
pub(super) struct Preview(NamedTempFile);
impl Preview {
    pub fn path(&self) -> &Path {
        self.0.path()
    }
}
impl Drop for Preview {
    fn drop(&mut self) {
        LIVE.lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(self.path());
    }
}
pub fn preview_size(path: &Path) -> Option<(f32, f32)> {
    LIVE.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(path)
        .copied()
}

pub(super) fn preview(root: &Path, image: &RgbImage) -> Result<Preview, String> {
    let error = "Could not cache the preview.";
    fs::create_dir_all(root).map_err(|_| error)?;
    let mut file = Builder::new()
        .prefix("mf-preview-")
        .rand_bytes(22)
        .suffix(".jpg")
        .tempfile_in(root)
        .map_err(|_| error)?;
    let mut writer = BufWriter::new(&mut file);
    JpegEncoder::new_with_quality(&mut writer, 92)
        .encode_image(image)
        .map_err(|_| error)?;
    writer.flush().map_err(|_| error)?;
    drop(writer);
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).insert(
        file.path().to_owned(),
        (image.width() as f32, image.height() as f32),
    );
    Ok(Preview(file))
}

pub(super) fn export(
    path: &Path,
    image: &RgbImage,
    recipe: Recipe,
    metadata: bool,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let folder = path.parent().ok_or("Missing export folder.")?;
    let error = "Could not write the PNG. Check folder permissions and free space.";
    let mut file = NamedTempFile::new_in(folder).map_err(|_| error)?;
    let mut writer = BufWriter::new(&mut file);
    let mut info = png::Info::with_size(image.width(), image.height());
    info.color_type = png::ColorType::Rgb;
    if recipe.space == Space::P3 {
        info.icc_profile = Some(
            ColorProfile::new_display_p3()
                .encode()
                .map_err(|_| "Could not create P3 profile.")?
                .into(),
        );
    }
    let mut encoder = png::Encoder::with_info(&mut writer, info).map_err(|_| error)?;
    if recipe.space == Space::Srgb {
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    }
    if metadata {
        let text = serde_json::to_string(&recipe).map_err(|_| error)?;
        encoder
            .add_text_chunk("Moonframe Recipe".into(), text)
            .map_err(|_| error)?;
    }
    let mut png = encoder.write_header().map_err(|_| error)?;
    png.write_image_data(image).map_err(|_| error)?;
    png.finish().map_err(|_| error)?;
    writer.flush().map_err(|_| error)?;
    drop(writer);
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    file.persist_noclobber(path)
        .map_err(|e| match e.error.kind() {
            std::io::ErrorKind::AlreadyExists => {
                "Choose a new filename. Film Lab never replaces files."
            },
            _ => error,
        })?;
    Ok(())
}
