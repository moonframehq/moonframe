//! GPUI-backed `TextMeasurer` for `moonframe-html`.
//!
//! Instantiates a thread-local `WindowTextSystem` from `Arc<TextSystem>` on the
//! `html-layout` worker thread so off-UI-thread litehtml text metrics and
//! word advances match GPUI's paint pass to the subpixel without touching the
//! main thread.

use {
    gpui_kit::{
        Font, FontStyle, FontWeight, SharedString, TextRun, TextSystem, WindowTextSystem, black, px,
    },
    moonframe_html::{FontSpec, ResolvedFontMetrics, TextMeasurer},
    std::{cell::RefCell, collections::HashMap, sync::Arc},
};

/// Maximum cached `(font, word)` width entries per worker thread.
const MAX_WORD_CACHE: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct FontCacheKey {
    family: String,
    size_tenths: u32,
    weight: u16,
    italic: bool,
}

impl FontCacheKey {
    fn from_spec(spec: &FontSpec) -> Self {
        Self {
            family: spec.family.clone(),
            size_tenths: (spec.size_px.max(1.0) * 10.0).round() as u32,
            weight: spec.weight,
            italic: spec.italic,
        }
    }
}

struct ThreadCache {
    window_text: WindowTextSystem,
    metrics: HashMap<FontCacheKey, ResolvedFontMetrics>,
    widths: HashMap<(FontCacheKey, String), f32>,
}

thread_local! {
    static WORKER_CACHE: RefCell<Option<ThreadCache>> = const { RefCell::new(None) };
}

/// Thread-safe GPUI text measurer shared with [`moonframe_html::LayoutWorker`].
pub struct GpuiTextMeasurer {
    text_system: Arc<TextSystem>,
}

impl GpuiTextMeasurer {
    pub fn new(text_system: Arc<TextSystem>) -> Self {
        Self { text_system }
    }

    fn with_cache<R>(&self, f: impl FnOnce(&mut ThreadCache) -> R) -> R {
        WORKER_CACHE.with(|cell| {
            let mut slot = cell.borrow_mut();
            let cache = slot.get_or_insert_with(|| ThreadCache {
                window_text: WindowTextSystem::new(Arc::clone(&self.text_system)),
                metrics: HashMap::new(),
                widths: HashMap::new(),
            });
            f(cache)
        })
    }
}

pub(crate) fn gpui_font(spec: &FontSpec) -> Font {
    let mut font = gpui_kit::font(SharedString::from(spec.family.clone()));
    font.weight = FontWeight(f32::from(spec.weight));
    font.style = if spec.italic {
        FontStyle::Italic
    } else {
        FontStyle::Normal
    };
    font
}

impl TextMeasurer for GpuiTextMeasurer {
    fn font_metrics(&self, spec: &FontSpec) -> ResolvedFontMetrics {
        let key = FontCacheKey::from_spec(spec);
        self.with_cache(|cache| {
            if let Some(&cached) = cache.metrics.get(&key) {
                return cached;
            }
            let size_px = spec.size_px.max(1.0);
            let font = gpui_font(spec);
            let font_id = cache.window_text.resolve_font(&font);
            let size = px(size_px);
            let ascent = f32::from(cache.window_text.ascent(font_id, size)).abs();
            let descent = f32::from(cache.window_text.descent(font_id, size)).abs();
            let x_height = f32::from(cache.window_text.x_height(font_id, size)).abs();
            let ch_width = cache
                .window_text
                .ch_advance(font_id, size)
                .map(f32::from)
                .unwrap_or(size_px * 0.55)
                .abs();
            let ascent = if ascent > 0.5 {
                ascent
            } else {
                size_px * 0.85
            };
            let descent = if descent > 0.5 {
                descent
            } else {
                size_px * 0.25
            };
            let height = ascent + descent;
            let resolved = ResolvedFontMetrics {
                height,
                ascent,
                descent,
                x_height: if x_height > 0.5 {
                    x_height
                } else {
                    size_px * 0.52
                },
                ch_width: if ch_width > 0.5 {
                    ch_width
                } else {
                    size_px * 0.55
                },
                line_height: height,
            };
            if cache.metrics.len() >= 512 {
                cache.metrics.clear();
            }
            cache.metrics.insert(key, resolved);
            resolved
        })
    }

    fn text_width(&self, spec: &FontSpec, text: &str) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let key = FontCacheKey::from_spec(spec);
        self.with_cache(|cache| {
            if text.len() <= 64
                && let Some(&w) = cache.widths.get(&(key.clone(), text.to_owned()))
            {
                return w;
            }
            let font = gpui_font(spec);
            let size = px(spec.size_px.max(1.0));
            // GPUI's single-line shaper forbids embedded newlines; strip if present.
            let clean: String;
            let slice = if text.contains('\n') {
                clean = text.replace('\n', " ");
                clean.as_str()
            } else {
                text
            };
            let run = TextRun {
                len: slice.len(),
                font,
                color: black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let layout = cache.window_text.layout_line(slice, size, &[run], None);
            let width = f32::from(layout.width).max(0.0);
            if text.len() <= 64 {
                if cache.widths.len() >= MAX_WORD_CACHE {
                    cache.widths.clear();
                }
                cache.widths.insert((key, text.to_owned()), width);
            }
            width
        })
    }
}
