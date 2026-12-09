//! A text size as a view or a rule writes it: a step on the theme's scale
//! (`size = "large"`), or pixels (`size = 15`) for text that must match a
//! design drawn at a size the scale has no step for. Both follow the page
//! zoom: a step scales the theme's font size, which the zoom already
//! scales, and pixels are lengths a mod gives, which it scales too.

use {
    super::TextSize,
    crate::{
        Error,
        read::{Cx, Read, within},
    },
    std::ops::RangeInclusive,
};

/// The pixels a numeric `size` may ask for.
pub const TEXT_PIXELS: RangeInclusive<f32> = 6.0..=96.0;

/// The multiples of the text's size a `line_height` may ask for, as the
/// mono font's.
pub const LINE_HEIGHTS: RangeInclusive<f32> = 0.8..=3.0;

impl TextSize {
    /// How many times the theme's font size this step is.
    pub fn scale(self) -> f32 {
        match self {
            Self::Small => 0.85,
            Self::Normal => 1.0,
            Self::Large => 1.2,
            Self::Title => 1.5,
            Self::Headline => 1.75,
            Self::Display => 2.25,
            Self::Hero => 3.0,
        }
    }
}

/// A text size: a named step, or pixels at 100% zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FontSize {
    Step(TextSize),
    Pixels(f32),
}

impl FontSize {
    /// The size in the window's pixels: a step times `base`, the theme's
    /// font size (already at the zoom), or pixels times `zoom`.
    pub fn pixels(self, base: f32, zoom: f32) -> f32 {
        match self {
            Self::Step(step) => base * step.scale(),
            Self::Pixels(pixels) => pixels * zoom,
        }
    }
}

impl From<TextSize> for FontSize {
    fn from(step: TextSize) -> Self {
        Self::Step(step)
    }
}

impl Read for FontSize {
    fn read(value: &mlua::Value, cx: &Cx) -> Result<Self, Error> {
        match value {
            mlua::Value::String(_) => TextSize::read(value, cx).map(Self::Step),
            mlua::Value::Integer(_) | mlua::Value::Number(_) => {
                let pixels = f32::read(value, cx)?;
                within(pixels, TEXT_PIXELS, cx)
                    .map(Self::Pixels)
                    .map_err(|_| {
                        cx.fail(format!(
                            "a text size in pixels is from {} to {}",
                            TEXT_PIXELS.start(),
                            TEXT_PIXELS.end()
                        ))
                    })
            },
            _ => Err(cx.fail(format!(
                "expected one of {} or pixels from {} to {}",
                TextSize::NAMES.join(", "),
                TEXT_PIXELS.start(),
                TEXT_PIXELS.end()
            ))),
        }
    }
}
