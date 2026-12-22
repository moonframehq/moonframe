//! Headless GPUI litehtml capture runner for the pixel-fidelity harness
//! (`apps/moonmail/scripts/fidelity/run.py`).
//!
//! Renders each HTML email template through Moonmail's production sanitizer,
//! `NativeDocument`, `LayoutWorker`, and GPUI `ReaderView`, exporting both the
//! GPUI PNG and the exact sanitized HTML document for WKWebView comparison.

use {
    crate::{
        fonts::ReaderFont,
        native_reader::{NativeDocument, ReaderView},
        page,
        reader_backend::{DocumentSlot, NativePages},
    },
    anyhow::{Context as _, Result},
    base64::{Engine as _, engine::general_purpose::STANDARD},
    moonframe::{
        Data, HostView as _,
        gpui_kit::{self as kit, AppContext as _, HeadlessAppContext, base::Root, px, size},
    },
    serde::{Deserialize, Serialize},
    std::{
        collections::HashMap,
        io::Cursor,
        path::{Path, PathBuf},
        sync::Arc,
        time::{Duration, Instant},
    },
};

#[derive(Deserialize)]
struct Manifest {
    width: f32,
    height: f32,
    #[serde(default)]
    dark: bool,
    gpui_dir: PathBuf,
    html_dir: PathBuf,
    cases: Vec<ManifestCase>,
}

#[derive(Deserialize)]
struct ManifestCase {
    name: String,
    path: PathBuf,
}

#[derive(Serialize)]
struct CaseResult {
    name: String,
    parse_us: u64,
    layout_us: u64,
    draw_us: u64,
    frame_us: u64,
    content_width: f32,
    content_height: f32,
}

fn synthetic_cid_badge() -> Result<String> {
    let mut img = image::RgbaImage::new(48, 48);
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let border = x < 3 || y < 3 || x >= 45 || y >= 45;
        let stripe = ((x + y) / 8) % 2 == 0;
        *pixel = if border {
            image::Rgba([0x0b, 0x57, 0xd0, 0xff])
        } else if stripe {
            image::Rgba([0xd8, 0xe8, 0xff, 0xff])
        } else {
            image::Rgba([0x1d, 0x4e, 0xd8, 0xff])
        };
    }
    let mut bytes = Vec::new();
    img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)?;
    Ok(format!("data:image/png;base64,{}", STANDARD.encode(&bytes)))
}

pub(crate) fn run(manifest_path: &Path, results_path: &Path) -> Result<()> {
    let manifest: Manifest = serde_json::from_slice(&std::fs::read(manifest_path)?)?;
    std::fs::create_dir_all(&manifest.gpui_dir)?;
    std::fs::create_dir_all(&manifest.html_dir)?;

    let mut embedded = HashMap::new();
    embedded.insert("badge".to_owned(), synthetic_cid_badge()?);
    let embedded = Arc::new(embedded);
    let remote = Arc::new(HashMap::new());
    let font = ReaderFont::default();

    let slots = DocumentSlot::default();
    let mut cx = HeadlessAppContext::with_platform(
        kit::platform::current_platform(true).text_system(),
        Arc::new(()),
        kit::platform::current_headless_renderer,
    );
    cx.update(kit::init);

    let mut reader = None;
    let handle = cx.open_window(
        size(px(manifest.width), px(manifest.height)),
        |window, cx| {
            let view = cx.new(|cx| ReaderView::new(slots.clone(), &Data::Nil, cx));
            reader = Some(view.clone());
            cx.new(|cx| Root::new(view, window, cx))
        },
    )?;
    let reader = reader.context("Missing fidelity ReaderView")?;

    let mut results = Vec::with_capacity(manifest.cases.len());
    for (idx, case) in manifest.cases.iter().enumerate() {
        let revision = (idx as u64) + 1;
        let raw_html = std::fs::read_to_string(&case.path)
            .with_context(|| format!("read template {}", case.path.display()))?;
        let clean = page::sanitize_images(&raw_html, Arc::clone(&embedded), Arc::clone(&remote));
        let expects_gradient = raw_html.contains("linear-gradient(");
        let expects_cid_image = raw_html.contains("cid:badge");
        let expects_rtl = raw_html.contains("dir=\"rtl\"");
        if expects_gradient {
            anyhow::ensure!(
                clean.contains("linear-gradient("),
                "fidelity corpus {} lost linear-gradient during sanitization",
                case.name
            );
        }
        if expects_cid_image {
            anyhow::ensure!(
                clean.contains("data:image/png;base64,"),
                "fidelity corpus {} lost cid:badge image during sanitization",
                case.name
            );
        }
        if expects_rtl {
            anyhow::ensure!(
                clean.contains("dir=\"rtl\""),
                "fidelity corpus {} lost dir=\"rtl\" during sanitization",
                case.name
            );
        }
        let full_doc = page::document(&clean, &font);
        std::fs::write(
            manifest.html_dir.join(format!("{}.html", case.name)),
            &full_doc,
        )?;

        let native_doc = Arc::new(NativeDocument::parse(&clean, &font));
        slots.replace(NativePages {
            revision,
            plain: Some(Arc::clone(&native_doc)),
            rich: Some(native_doc),
        });

        let props = Data::map([
            ("revision", Data::Integer(revision as i64)),
            ("rich", Data::Bool(true)),
            ("dark", Data::Bool(manifest.dark)),
        ]);

        let begin = Instant::now();
        cx.update_entity(&reader, |view, cx| {
            view.set_props(&props, cx);
            cx.notify();
        });

        // Drive layout & draw until the off-UI-thread LayoutWorker has produced
        // the DisplayList for this exact revision, then paint & capture.
        let (dl_stats, content_width, content_height) = loop {
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })?;
            if let Some(info) =
                cx.read_entity(&reader, |view, cx| view.ready_revision_stats(revision, cx))
            {
                break info;
            }
            anyhow::ensure!(
                begin.elapsed() < Duration::from_secs(10),
                "GPUI litehtml fidelity render timed out on {}",
                case.name
            );
            std::thread::sleep(Duration::from_millis(1));
        };

        // One final draw with the committed DisplayList before capturing pixels.
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })?;
        if let Some((gradients, images)) =
            cx.read_entity(&reader, |view, cx| view.ready_feature_counts(revision, cx))
        {
            if expects_gradient {
                anyhow::ensure!(
                    gradients > 0,
                    "fidelity corpus {} produced 0 LinearGradient commands in GPUI",
                    case.name
                );
            }
            if expects_cid_image {
                anyhow::ensure!(
                    images > 0,
                    "fidelity corpus {} produced 0 Image commands in GPUI",
                    case.name
                );
            }
        }
        let shot = cx.capture_screenshot(handle.into())?;
        let frame_us = begin.elapsed().as_micros() as u64;
        shot.save(manifest.gpui_dir.join(format!("{}.png", case.name)))?;

        results.push(CaseResult {
            name: case.name.clone(),
            parse_us: dl_stats.parse_us,
            layout_us: dl_stats.layout_us,
            draw_us: dl_stats.draw_us,
            frame_us,
            content_width,
            content_height,
        });
    }

    std::fs::write(results_path, serde_json::to_vec_pretty(&results)?)?;
    Ok(())
}
