//! A document's colors on Rune: its body in the color around it (the
//! `markdown` rule's, its `tone`, or an ancestor's), and its links as the
//! `markdown-link` part says: their `color`, the underline's `border_color`
//! (or none, `border = "none"`), and under the pointer a `:hover` rule's
//! `color`, `background` and `border_color`.
//!
//! Without a `markdown-link` rule, links keep Rune's look: the text's ink,
//! underlined in it.

use {
    crate::{style::Ink, theme::Palette},
    moonframe_core::{Border, Resolved, Token},
    rune::{Color, LinkPaint, Span},
    rune_kit::{Kit, MarkdownStyle},
};

/// How a document's links look, at rest and under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LinkLook {
    pub(super) color: Color,
    /// `None`: not underlined.
    pub(super) underline: Option<Color>,
    pub(super) hover: HoverLook,
}

/// What changes under the pointer; `None` keeps the resting look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct HoverLook {
    pub(super) color: Option<Color>,
    pub(super) background: Option<Color>,
    pub(super) underline: Option<Color>,
}

impl LinkLook {
    /// The `markdown-link` part's look over links in `text`, the body's
    /// ink; `None` when no rule sets any of it, for Rune's own look.
    pub(super) fn of(link: &Resolved, text: Color, palette: Palette<'_>) -> Option<Self> {
        let (rest, hover) = (&link.base, &link.hover);
        let set = rest.color.is_some()
            || rest.border_color.is_some()
            || rest.border.is_some()
            || hover.color.is_some()
            || hover.background.is_some()
            || hover.border_color.is_some();
        if !set {
            return None;
        }
        let paint = |color: &moonframe_core::Color| palette.color(color);
        let color = rest.color.as_ref().map_or(text, paint);
        let own_underline = rest.border_color.as_ref().map(paint);
        let underline = (rest.border != Some(Border::None)).then(|| own_underline.unwrap_or(color));
        let hover_color = hover.color.as_ref().map(paint);
        // An underline drawn in the link's color follows it to its hover
        // color; one of its own keeps its color. A hover `border_color`
        // underlines, even a link with none at rest.
        let hover_underline = hover.border_color.as_ref().map(paint).or_else(|| {
            underline.map(|underline| match own_underline {
                Some(_) => underline,
                None => hover_color.unwrap_or(color),
            })
        });
        Some(Self {
            color,
            underline,
            hover: HoverLook {
                color: hover_color,
                background: hover.background.as_ref().map(paint),
                underline: hover_underline,
            },
        })
    }

    /// Its resting look, as a span over the link's text.
    pub(super) fn span(self) -> Span {
        Span {
            color: Some(self.color),
            underline: self.underline,
            ..Span::default()
        }
    }

    /// Its look under the pointer, over the resting one.
    pub(super) fn paint(self) -> LinkPaint {
        let hover = self.hover;
        let paint = LinkPaint::new();
        let paint = match hover.color {
            Some(color) => paint.color(color),
            None => paint,
        };
        let paint = match hover.background {
            Some(background) => paint.bg(background),
            None => paint,
        };
        match hover.underline {
            Some(underline) => paint.underline(underline),
            None => paint,
        }
    }
}

/// `style` with its body text in `ink`'s color when that is not the
/// theme's foreground, which Rune's document leaves at its own text color.
/// Code and quotes keep that text color, as GPUI's keep their parts'.
pub(super) fn body(style: MarkdownStyle, ink: Ink, palette: Palette<'_>) -> MarkdownStyle {
    if ink.color == palette.token(Token::Foreground) {
        return style;
    }
    let kit = Kit::neutral(palette.dark);
    let (text, rule) = (kit.c.text_base, kit.c.layer_03);
    // As Rune's defaults: a rule 2 points wide, 12 before the text.
    style
        .text(ink.color)
        .code_block_text(text)
        .quote(rule, 2., 12., text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        moonframe_core::{Paint, Style},
    };

    fn palette() -> Palette<'static> {
        Palette {
            dark: false,
            overrides: &[],
        }
    }

    fn token(token: Token) -> moonframe_core::Color {
        moonframe_core::Color {
            paint: Paint::Token(token),
            alpha: 1.,
        }
    }

    fn look(base: Style, hover: Style) -> Option<LinkLook> {
        let resolved = Resolved {
            base,
            hover,
            ..Resolved::default()
        };
        LinkLook::of(&resolved, Color::BLACK, palette())
    }

    #[test]
    fn no_rule_keeps_runes_own_look() {
        assert_eq!(look(Style::default(), Style::default()), None);
    }

    #[test]
    fn a_link_takes_its_color_and_a_light_underline_of_its_own() {
        let underline = moonframe_core::Color {
            alpha: 0.3,
            ..token(Token::Foreground)
        };
        let base = Style {
            color: Some(token(Token::Foreground)),
            border_color: Some(underline),
            ..Style::default()
        };
        let look = look(base, Style::default()).unwrap();
        let foreground = palette().token(Token::Foreground);
        assert_eq!(look.color, foreground);
        assert_eq!(look.underline, Some(palette().color(&underline)));
        // Under the pointer the underline keeps its own color.
        assert_eq!(look.hover.underline, look.underline);
        assert_eq!(look.span().color, Some(foreground));
    }

    #[test]
    fn an_underline_in_the_link_color_follows_it_to_its_hover_color() {
        let base = Style {
            color: Some(token(Token::Foreground)),
            ..Style::default()
        };
        let hover = Style {
            color: Some(token(Token::Danger)),
            background: Some(token(Token::Muted)),
            ..Style::default()
        };
        let look = look(base, hover).unwrap();
        let danger = palette().token(Token::Danger);
        assert_eq!(look.underline, Some(palette().token(Token::Foreground)));
        assert_eq!(look.hover.color, Some(danger));
        assert_eq!(look.hover.underline, Some(danger));
        assert_eq!(look.hover.background, Some(palette().token(Token::Muted)));
    }

    #[test]
    fn border_none_drops_the_underline_until_a_hover_brings_one() {
        let base = Style {
            border: Some(Border::None),
            ..Style::default()
        };
        let rest = look(base.clone(), Style::default()).unwrap();
        assert_eq!(rest.color, Color::BLACK, "the body's ink without a color");
        assert_eq!(rest.underline, None);
        assert_eq!(rest.hover.underline, None);
        let hover = Style {
            border_color: Some(token(Token::Accent)),
            ..Style::default()
        };
        let hovered = look(base, hover).unwrap();
        assert_eq!(hovered.underline, None);
        assert_eq!(
            hovered.hover.underline,
            Some(palette().token(Token::Accent))
        );
    }

    #[test]
    fn the_body_keeps_runes_text_color_under_the_theme_foreground() {
        let ink = |color| Ink {
            color,
            base: 14.,
            size: 14.,
            weight: 400.,
            mono: false,
            line_height: None,
        };
        let neutral = MarkdownStyle::neutral(false);
        let foreground = ink(palette().token(Token::Foreground));
        let kept = body(neutral.clone(), foreground, palette());
        assert_eq!(format!("{kept:?}"), format!("{neutral:?}"));
        let muted = ink(palette().token(Token::MutedForeground));
        let changed = body(neutral.clone(), muted, palette());
        assert_ne!(format!("{changed:?}"), format!("{neutral:?}"));
    }
}
