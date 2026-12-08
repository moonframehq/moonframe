use {
    crate::{style::Ink, theme::Palette},
    moonframe_core::{FontSize, Style, TextSize},
    rune::Color,
};

fn ink() -> Ink {
    Ink {
        color: Color::WHITE,
        base: 14.,
        size: 14.,
        weight: 400.,
        mono: false,
        line_height: None,
    }
}

fn palette() -> Palette<'static> {
    Palette {
        dark: true,
        overrides: &[],
    }
}

fn sized(size: FontSize) -> Style {
    Style {
        size: Some(size),
        ..Style::default()
    }
}

#[test]
fn a_size_in_pixels_is_the_pixels_given() {
    assert_eq!(
        ink().under(&sized(FontSize::Pixels(15.)), palette()).size,
        15.
    );
}

#[test]
fn children_keep_a_size_in_pixels_until_they_name_their_own() {
    let parent = ink().under(&sized(FontSize::Pixels(16.)), palette());
    assert_eq!(parent.under(&Style::default(), palette()).size, 16.);
    let small = sized(TextSize::Small.into());
    assert_eq!(parent.under(&small, palette()).size, 14. * 0.85);
}

#[test]
fn a_line_height_is_inherited_as_a_multiple_of_each_size() {
    let default = ink().text_style().line_height;
    let loose = ink().under(
        &Style {
            line_height: Some(1.7),
            ..Style::default()
        },
        palette(),
    );
    assert_eq!(loose.text_style().line_height, 14. * 1.7);
    let larger = loose.under(&sized(FontSize::Pixels(20.)), palette());
    assert_eq!(larger.text_style().line_height, 20. * 1.7);
    // Unset, the line keeps GPUI's height.
    assert_eq!(ink().text_style().line_height, default);
}
