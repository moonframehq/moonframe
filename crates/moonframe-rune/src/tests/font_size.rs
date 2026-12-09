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

#[test]
fn inputs_use_direct_and_inherited_line_height() {
    let main = r#"
return mod {
	view = function()
		return ui.column {
			ui.input { id = "default-one", value = "a" },
			ui.input { id = "direct-one", value = "b", style = { line_height = 2 } },
			ui.column { style = { line_height = 2 },
				ui.input { id = "inherited-one", value = "c" },
				ui.input { id = "overridden-one", value = "d", style = { line_height = 1 } },
			},
			ui.input { id = "default-many", multiline = true, rows = 3, value = "a\nb\nc" },
			ui.input { id = "direct-many", multiline = true, rows = 3, value = "a\nb\nc", style = { line_height = 2 } },
			ui.column { style = { line_height = 2 },
				ui.input { id = "inherited-many", multiline = true, rows = 3, value = "a\nb\nc" },
			},
		}
	end,
}
"#;
    let dir = super::folder(main);
    let window = super::open(dir.path());
    let heights: Vec<f32> = window
        .elements()
        .iter()
        .filter(|element| element.role == "textbox")
        .map(|element| element.rect[3])
        .collect();
    assert_eq!(heights.len(), 7, "all inputs drawn: {heights:?}");
    let [
        default_one,
        direct_one,
        inherited_one,
        overridden_one,
        default_many,
        direct_many,
        inherited_many,
    ] = [
        heights[0], heights[1], heights[2], heights[3], heights[4], heights[5], heights[6],
    ];
    // 14 px at 1.4 rounds to 20, at 2 is 28, at 1 is 14; padding is 12.
    assert!(
        (direct_one - default_one - 8.).abs() < 0.6,
        "direct single-line: {default_one} vs {direct_one}"
    );
    assert!(
        (inherited_one - direct_one).abs() < 0.6,
        "inherited single-line: {inherited_one} vs {direct_one}"
    );
    assert!(
        (inherited_one - overridden_one - 14.).abs() < 0.6,
        "overridden single-line: {inherited_one} vs {overridden_one}"
    );
    assert!(
        (default_many - (3. * 20. + 12.)).abs() < 0.6,
        "default multiline: {default_many}"
    );
    assert!(
        (direct_many - (3. * 28. + 12.)).abs() < 0.6,
        "direct multiline: {direct_many}"
    );
    assert!(
        (inherited_many - direct_many).abs() < 0.6,
        "inherited multiline: {inherited_many} vs {direct_many}"
    );
}
