//! The view's colors, from the app's theme: nodes on the card color with
//! the border's outline, edges in the muted text color, the selection in
//! the accent. A tone tints a node; a fill of its own replaces the card.

use {
    crate::{
        export::{NodeColors, Paint, Pen},
        model::{NodeKind, Tone},
    },
    gpui_kit::{component::ActiveTheme as _, *},
};

/// Every color the view paints with, read from the theme once a frame.
#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Hsla,
    pub card: Hsla,
    pub outline: Hsla,
    pub text: Hsla,
    pub quiet: Hsla,
    pub edge: Hsla,
    pub accent: Hsla,
    pub note: Hsla,
    pub note_text: Hsla,
    pub dark: bool,
}

impl Palette {
    pub fn of(cx: &App) -> Self {
        let theme = cx.theme();
        let dark = theme.is_dark();
        Self {
            background: theme.background,
            card: theme.popover,
            outline: theme.border,
            text: theme.foreground,
            quiet: theme.muted_foreground,
            edge: theme.muted_foreground,
            accent: theme.primary,
            note: if dark {
                hsla(48.0 / 360.0, 0.55, 0.30, 1.0)
            } else {
                hsla(48.0 / 360.0, 0.95, 0.80, 1.0)
            },
            note_text: if dark {
                hsla(48.0 / 360.0, 0.4, 0.92, 1.0)
            } else {
                hsla(30.0 / 360.0, 0.5, 0.18, 1.0)
            },
            dark,
        }
    }

    pub fn tone(&self, tone: Tone, cx: &App) -> Hsla {
        let theme = cx.theme();
        match tone {
            Tone::Accent => theme.primary,
            Tone::Success => theme.success,
            Tone::Warning => theme.warning,
            Tone::Danger => theme.danger,
            Tone::Muted => theme.muted_foreground,
        }
    }

    /// A node's fill, outline and text color.
    pub fn node(
        &self,
        kind: NodeKind,
        tone: Option<Tone>,
        fill: Option<&str>,
        cx: &App,
    ) -> (Hsla, Hsla, Hsla) {
        if let Some(color) = fill.and_then(hex) {
            return self.filled(color);
        }
        match (kind, tone) {
            (NodeKind::Text, _) => (transparent_black(), transparent_black(), self.text),
            (NodeKind::Note, None) => (self.note, self.note.darken(0.1), self.note_text),
            (_, Some(tone)) => {
                let color = self.tone(tone, cx);
                (
                    self.card.blend(color.opacity(0.14)),
                    color.opacity(0.8),
                    self.text,
                )
            },
            (_, None) => (self.card, self.outline, self.text),
        }
    }

    /// The colors of a node with a fill of its own.
    fn filled(&self, color: Hsla) -> (Hsla, Hsla, Hsla) {
        // A light fill keeps dark text in either theme.
        let text = if color.l > 0.6 {
            hsla(0.0, 0.0, 0.12, 1.0)
        } else {
            hsla(0.0, 0.0, 0.96, 1.0)
        };
        let outline = color
            .blend(self.outline.opacity(0.9))
            .opacity(1.0)
            .darken(0.15);
        (color, outline, text)
    }
}

trait Darken {
    fn darken(self, by: f32) -> Self;
}

impl Darken for Hsla {
    fn darken(self, by: f32) -> Self {
        Hsla {
            l: (self.l - by).max(0.0),
            ..self
        }
    }
}

/// `#rgb` or `#rrggbb` as a color.
pub fn hex(text: &str) -> Option<Hsla> {
    let digits = text.strip_prefix('#')?;
    let value = match digits.len() {
        3 => {
            let v = u32::from_str_radix(digits, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
            ((r * 17) << 16) | ((g * 17) << 8) | (b * 17)
        },
        6 => u32::from_str_radix(digits, 16).ok()?,
        _ => return None,
    };
    Some(rgb(value).into())
}

/// `color` as `#rrggbb`, without its alpha.
fn opaque(color: Hsla) -> String {
    let rgb = color.to_rgb();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(rgb.r), byte(rgb.g), byte(rgb.b))
}

/// The theme's colors for an SVG export, so it matches the view, light or
/// dark.
pub fn export_colors(cx: &App) -> crate::export::Colors {
    let p = Palette::of(cx);
    let theme = cx.theme();
    let hex = opaque;
    crate::export::Colors {
        background: hex(p.background),
        card: hex(p.card),
        outline: hex(p.outline),
        text: hex(p.text),
        quiet: hex(p.quiet),
        edge: hex(p.edge),
        accent: hex(p.accent),
        success: hex(theme.success),
        warning: hex(theme.warning),
        danger: hex(theme.danger),
    }
}

/// `diagram` laid out as `layout`, as SVG in the theme's colors and font,
/// its nodes colored and its labels set as the view does it; `highlight` ids in the
/// accent.
pub fn export_svg(
    diagram: &crate::model::Diagram,
    layout: &crate::layout::Layout,
    highlight: &[String],
    window: &mut Window,
    cx: &App,
) -> String {
    let palette = Palette::of(cx);
    let paint = |color: Hsla| Paint::faded(&opaque(color), color.a);
    let node = |kind, tone, fill: Option<&str>| {
        let (fill, outline, text) = palette.node(kind, tone, fill, cx);
        NodeColors {
            fill: paint(fill),
            outline: paint(outline),
            text: paint(text),
        }
    };
    crate::export::svg(diagram, layout, &export_colors(cx), highlight, &mut Pen {
        font: &cx.theme().font_family,
        node: &node,
        measure: &mut |text, size, bold| super::paint::text_line(text, size, bold, window, cx),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::{Palette, hex, opaque},
        gpui_kit::black,
    };

    #[test]
    fn a_dark_fill_gets_light_text_and_a_light_fill_dark() {
        let c = black();
        let palette = Palette {
            background: c,
            card: c,
            outline: c,
            text: c,
            quiet: c,
            edge: c,
            accent: c,
            note: c,
            note_text: c,
            dark: true,
        };
        let text = |fill| opaque(palette.filled(hex(fill).unwrap()).2);
        assert_eq!(text("#18181b"), "#f5f5f5");
        assert_eq!(text("#fde68a"), "#1f1f1f");
    }

    #[test]
    fn hex_reads_both_lengths() {
        assert_eq!(hex("#fff"), hex("#ffffff"));
        assert!(hex("#12345").is_none());
        assert!(hex("blue").is_none());
    }
}
