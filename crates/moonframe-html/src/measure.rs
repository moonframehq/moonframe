//! Pluggable font metrics and text width measurement for litehtml.

use crate::types::FontSpec;

/// Font metrics reported back to litehtml's `document_container::create_font`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedFontMetrics {
    pub height: f32,
    pub ascent: f32,
    pub descent: f32,
    pub x_height: f32,
    pub ch_width: f32,
    pub line_height: f32,
}

impl ResolvedFontMetrics {
    pub fn fallback(size_px: f32) -> Self {
        let size = size_px.max(1.0);
        let ascent = (size * 0.88).round().max(1.0);
        let descent = (size * 0.24).round().max(1.0);
        let height = ascent + descent;
        Self {
            height,
            ascent,
            descent,
            x_height: (size * 0.52).max(1.0),
            ch_width: (size * 0.55).max(1.0),
            line_height: height,
        }
    }
}

/// Thread-safe font metric and text advance measurer used on the layout worker.
pub trait TextMeasurer: Send + Sync {
    fn font_metrics(&self, spec: &FontSpec) -> ResolvedFontMetrics;
    fn text_width(&self, spec: &FontSpec, text: &str) -> f32;
}

/// Deterministic, dependency-free heuristic measurer for headless tests and fallback use.
#[derive(Clone, Copy, Debug, Default)]
pub struct FallbackMeasurer;

impl TextMeasurer for FallbackMeasurer {
    fn font_metrics(&self, spec: &FontSpec) -> ResolvedFontMetrics {
        ResolvedFontMetrics::fallback(spec.size_px)
    }

    fn text_width(&self, spec: &FontSpec, text: &str) -> f32 {
        let size = spec.size_px.max(1.0);
        let mono = is_monospace_family(&spec.family);
        let bold_factor = if spec.is_bold() {
            1.05
        } else {
            1.0
        };
        let mut width = 0.0f32;
        for ch in text.chars() {
            let factor = if mono {
                0.60
            } else {
                match ch {
                    ' ' | '\t' => 0.28,
                    'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' => 0.28,
                    'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' => 0.36,
                    'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.84,
                    'A'..='Z' => 0.68,
                    '0'..='9' => 0.56,
                    c if c as u32 > 0x2E80 => 1.0,
                    _ => 0.54,
                }
            };
            width += size * factor * bold_factor;
        }
        width
    }
}

/// Extracts the primary font family from a CSS `font-family` comma-separated list,
/// mapping generic CSS family names to clean cross-platform defaults.
pub fn primary_font_family<'a>(css_list: &'a str, default_family: &'a str) -> &'a str {
    for raw in css_list.split(',') {
        let candidate = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
        if candidate.is_empty() {
            continue;
        }
        return match candidate.to_ascii_lowercase().as_str() {
            "sans-serif" | "system-ui" | "-apple-system" | "blinkmacsystemfont" => {
                if default_family.is_empty() || default_family == ".AppleSystemUIFont" {
                    "Helvetica"
                } else {
                    default_family
                }
            },
            "serif" => "Times New Roman",
            "monospace" | "ui-monospace" => {
                if cfg!(target_os = "macos") {
                    "Menlo"
                } else if cfg!(target_os = "windows") {
                    "Consolas"
                } else {
                    "DejaVu Sans Mono"
                }
            },
            "cursive" | "fantasy" => "Georgia",
            _ => candidate,
        };
    }
    if default_family.is_empty() || default_family == ".AppleSystemUIFont" {
        "Helvetica"
    } else {
        default_family
    }
}

fn is_monospace_family(family: &str) -> bool {
    let lower = family.to_ascii_lowercase();
    lower.contains("mono")
        || lower.contains("courier")
        || lower.contains("menlo")
        || lower.contains("consolas")
        || lower.contains("fixed")
}
