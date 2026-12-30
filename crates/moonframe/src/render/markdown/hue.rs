//! The colors a word of a chat answer may take, as `:green[pass]`. They are
//! the theme's, moved toward the text's own color until they read on the
//! theme's background: a light theme's yellow would not.

use gpui_kit::{Hsla, Rgba, component::Theme};

/// The least contrast a word may have, WCAG's for text (AA).
const READABLE: f32 = 4.5;
/// How many steps lead from a hue to the text's color.
const STEPS: u8 = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hue {
    // keep-sorted start
    Accent,
    Blue,
    Green,
    Orange,
    Purple,
    Red,
    Yellow,
    // keep-sorted end
}

impl Hue {
    pub(super) fn named(name: &str) -> Option<Self> {
        Some(match name {
            // keep-sorted start
            "accent" => Self::Accent,
            "blue" => Self::Blue,
            "green" => Self::Green,
            "orange" => Self::Orange,
            "purple" => Self::Purple,
            "red" => Self::Red,
            "yellow" => Self::Yellow,
            // keep-sorted end
            _ => return None,
        })
    }

    fn themed(self, theme: &Theme) -> Rgba {
        match self {
            // keep-sorted start
            Self::Accent => theme.primary.into(),
            Self::Blue => theme.blue.into(),
            Self::Green => theme.success.into(),
            Self::Orange => mix(theme.danger.into(), theme.warning.into(), 0.5),
            Self::Purple => theme.magenta.into(),
            Self::Red => theme.danger.into(),
            Self::Yellow => theme.warning.into(),
            // keep-sorted end
        }
    }

    /// The hue as a word among text colored `body` takes it.
    pub(super) fn on(self, body: Hsla, theme: &Theme) -> Hsla {
        let hue = self.themed(theme);
        let body = Rgba::from(body);
        let background = Rgba::from(theme.background);
        (0..STEPS)
            .map(|step| mix(hue, body, f32::from(step) / f32::from(STEPS)))
            .find(|color| contrast(*color, background) >= READABLE)
            .unwrap_or(body)
            .into()
    }
}

fn mix(from: Rgba, to: Rgba, part: f32) -> Rgba {
    let channel = |from: f32, to: f32| from + (to - from) * part;
    Rgba {
        r: channel(from.r, to.r),
        g: channel(from.g, to.g),
        b: channel(from.b, to.b),
        a: channel(from.a, to.a),
    }
}

/// WCAG's contrast ratio, from 1 to 21.
fn contrast(one: Rgba, other: Rgba) -> f32 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

fn luminance(color: Rgba) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

#[cfg(test)]
mod tests {
    use {
        super::{Hue, READABLE, contrast},
        gpui_kit::{Hsla, Rgba, component::Theme, rgb},
    };

    #[test]
    fn a_hue_reads_on_a_light_and_a_dark_background() {
        for (background, body) in [(0xffffff, 0x0a0a0a), (0x101014, 0xf5f5f5)] {
            let mut theme = Theme::default();
            theme.background = rgb(background).into();
            // Neither reads on white, nor the last on black.
            theme.warning = rgb(0xe5e510).into();
            theme.success = rgb(0x23d18b).into();
            theme.blue = rgb(0x000080).into();
            let body: Hsla = rgb(body).into();
            for hue in [Hue::Yellow, Hue::Green, Hue::Blue, Hue::Orange] {
                let drawn = Rgba::from(hue.on(body, &theme));
                let ratio = contrast(drawn, rgb(background));
                // A hair under, for the way through HSL and back.
                assert!(ratio >= READABLE - 0.05, "{hue:?}: {ratio}");
                assert_ne!(Hsla::from(drawn), body, "{hue:?} lost its color");
            }
        }
    }
}
