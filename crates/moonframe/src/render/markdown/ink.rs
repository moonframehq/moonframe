//! The colors a document's text takes: its body the color around it (the
//! `markdown` rule's, its `tone`, or an ancestor's, as a `ui.text` takes
//! it), and its links the `markdown-link` rule's `color`.
//!
//! GPUI's text view follows the color around it only while it is given no
//! style of its own, and the `markdown-code` look needs one. So the style is
//! built here the way gpui-component builds it from the theme, with the
//! body and link colors laid over it. Where the color around it is the
//! theme's foreground and no link color is set, that is the style the view
//! had before.
//!
//! GPUI draws a link's underline itself, in its color at 40%, and has no
//! hover look for it: the part's other properties are Rune's alone.

use gpui_kit::{
    base::{TextView, TextViewStyle},
    component::Theme,
    *,
};

/// The style gpui-component gives every text view from the theme (its
/// `base_text_view_style`), which a text view with a style of its own
/// starts from.
fn themed(theme: &Theme) -> TextViewStyle {
    let radius = theme.semantic_tokens().radius.md;
    let mut table = StyleRefinement::default();
    table.corner_radii.top_left = Some(radius.into());
    table.corner_radii.top_right = Some(radius.into());
    table.corner_radii.bottom_left = Some(radius.into());
    table.corner_radii.bottom_right = Some(radius.into());
    let code_block = StyleRefinement {
        corner_radii: table.corner_radii.clone(),
        ..StyleRefinement::default()
    };
    let table_head = StyleRefinement::default()
        .bg(theme.table_head)
        .text_color(theme.table_head_foreground);
    TextViewStyle::default()
        .with_foreground(theme.foreground)
        .with_muted_foreground(theme.muted_foreground)
        .with_link(theme.link)
        .with_selection(theme.selection)
        .with_code_background(theme.muted)
        .with_border(theme.border)
        .with_code_block(code_block)
        .with_table(table)
        .with_table_head(table_head)
        .with_table_row_hover(theme.table_hover)
        .with_inline_code(HighlightStyle {
            background_color: Some(theme.accent),
            ..Default::default()
        })
        .with_dark(theme.is_dark())
}

/// A document's style: the theme's, its code blocks refined by `code`, its
/// body in `body` and its links in `link` when the stylesheet sets one.
pub(super) fn style(
    theme: &Theme,
    code: &StyleRefinement,
    body: Hsla,
    link: Option<Hsla>,
) -> TextViewStyle {
    let themed = themed(theme);
    let mut code_block = themed.code_block().clone();
    code_block.refine(code);
    let style = themed.with_code_block(code_block).with_foreground(body);
    match link {
        Some(link) => style.with_link(link),
        None => style,
    }
}

/// A text view inside a document (an alert's body) with its links in
/// `link`. Its body follows the color around it, read as it is laid out;
/// with no link color it is left to follow that color by itself.
#[derive(IntoElement)]
pub(super) struct Linked {
    pub(super) view: TextView,
    pub(super) link: Option<Hsla>,
}

impl RenderOnce for Linked {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Some(link) = self.link else {
            return self.view;
        };
        let body = window.text_style().color;
        let theme = component::ActiveTheme::theme(cx);
        let style = themed(theme).with_foreground(body).with_link(link);
        self.view.style(style)
    }
}

#[cfg(test)]
mod tests {
    use {
        super::{style, themed},
        gpui_kit::{StyleRefinement, Styled as _, component::Theme},
    };

    fn theme() -> Theme {
        Theme::default()
    }

    #[test]
    fn the_theme_foreground_and_no_link_color_keep_the_themed_style() {
        let theme = theme();
        let code = StyleRefinement::default();
        assert!(style(&theme, &code, theme.foreground, None) == themed(&theme));
    }

    #[test]
    fn the_body_and_link_take_their_colors() {
        let theme = theme();
        let code = StyleRefinement::default();
        let body = theme.muted_foreground;
        let link = theme.danger;
        let style = style(&theme, &code, body, Some(link));
        assert_eq!(style.foreground(), body);
        assert_eq!(style.link(), link);
        // What the body color does not reach keeps the theme's.
        assert_eq!(style.muted_foreground(), theme.muted_foreground);
    }

    #[test]
    fn the_code_part_refines_the_themed_code_block() {
        let theme = theme();
        let code = StyleRefinement::default().bg(theme.danger);
        let style = style(&theme, &code, theme.foreground, None);
        assert_eq!(style.code_block().background, Some(theme.danger.into()));
        // The theme's rounding stays under it.
        assert_eq!(
            style.code_block().corner_radii,
            themed(&theme).code_block().corner_radii
        );
    }
}
