use {
    super::*,
    crate::{FontSize, KeyType, TextSize},
};

fn view(element: &str) -> Result<Node, String> {
    view_of(&format!(
        "return mod {{ view = function() return {element} end }}"
    ))
}

/// Each text of a panel, resolved against the app's stylesheet: its own
/// `size` key, and the style's size and line height.
type Sizes = (Option<FontSize>, Option<FontSize>, Option<f32>);

fn panel_sizes(texts: &str, sheet: &str) -> Vec<Sizes> {
    let source = format!("return mod {{ view = function() return ui.panel {{ {texts} }} end }}");
    let dir = app(&[("probe", &source)]);
    write(dir.path(), "style.luau", sheet);
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let Some(Node::Panel(panel)) = workspace.slot("probe").unwrap().view() else {
        panic!("no panel");
    };
    let sheet = workspace.stylesheet();
    panel
        .children
        .iter()
        .map(|child| {
            let Node::Text(text) = child else {
                panic!("expected texts");
            };
            let style = sheet
                .resolve(Part::Text, &text.look, false, &Rules::default())
                .base;
            (text.size, style.size, style.line_height)
        })
        .collect()
}

#[test]
fn a_size_is_a_step_or_pixels_inline_in_rules_and_on_the_element() {
    let sizes = panel_sizes(
        r#"ui.text { "a", style = { size = 15 } },
        ui.text { "b", class = "body" },
        ui.text { "c", class = "body", style = { size = "small" } },
        ui.text { "d", size = 13.5 },
        ui.text { "e", size = "large" }"#,
        r#"return style { rules = { [".body"] = { size = 15, line_height = 1.7 } } }"#,
    );
    let px = |pixels| Some(FontSize::Pixels(pixels));
    assert_eq!(sizes, [
        (None, px(15.0), None),
        (None, px(15.0), Some(1.7)),
        // The element's own style outranks the class rule, step or pixels.
        (None, Some(FontSize::Step(TextSize::Small)), Some(1.7)),
        (px(13.5), None, None),
        (Some(FontSize::Step(TextSize::Large)), None, None),
    ]);
}

#[test]
fn font_size_still_reads_as_pixels_and_wins_in_its_own_table() {
    let sizes = panel_sizes(
        r#"ui.text { "a", style = { font_size = 14, size = "small" } },
        ui.text { "b", class = "sized" },
        ui.text { "c", class = "sized", style = { size = "large" } }"#,
        r#"return style { rules = { [".sized"] = { font_size = 11 } } }"#,
    );
    assert_eq!(sizes, [
        (None, Some(FontSize::Pixels(14.0)), None),
        (None, Some(FontSize::Pixels(11.0)), None),
        // A later layer's step replaces it, as any property's would.
        (None, Some(FontSize::Step(TextSize::Large)), None),
    ]);
}

#[test]
fn icons_and_documents_take_a_size_in_pixels() {
    let Ok(Node::Icon(icon)) = view(r#"ui.icon { "pin", size = 18 }"#) else {
        panic!("no icon");
    };
    assert_eq!(icon.size, Some(FontSize::Pixels(18.0)));
    let Ok(Node::Markdown(markdown)) = view(r##"ui.markdown { "# Notes", size = 15 }"##) else {
        panic!("no document");
    };
    assert_eq!(markdown.size, Some(FontSize::Pixels(15.0)));
    let Ok(Node::Markdown(markdown)) = view(r##"ui.markdown { "# Notes", size = "large" }"##)
    else {
        panic!("no document");
    };
    assert_eq!(markdown.size, Some(FontSize::Step(TextSize::Large)));
    let Ok(Node::Markdown(markdown)) = view(r##"ui.markdown "# Notes""##) else {
        panic!("no document");
    };
    assert_eq!(markdown.size, None);
}

#[test]
fn a_size_or_line_height_outside_its_range_is_refused() {
    for (element, said) in [
        (
            r#"ui.text { "x", size = 200 }"#,
            "a text size in pixels is from 6 to 96",
        ),
        (
            r#"ui.text { "x", style = { size = 2 } }"#,
            "a text size in pixels is from 6 to 96",
        ),
        (
            r##"ui.markdown { "# x", size = 120 }"##,
            "a text size in pixels is from 6 to 96",
        ),
        (r#"ui.text { "x", size = true }"#, "or pixels from 6 to 96"),
        (r#"ui.text { "x", size = "huge" }"#, "unknown `huge`"),
        (
            r#"ui.text { "x", style = { line_height = 5 } }"#,
            "expected 0.8 to 3",
        ),
        (r#"ui.text { "x", style = { font_size = 2 } }"#, "font_size"),
    ] {
        let error = view(element).unwrap_err();
        assert!(error.contains(said), "{element}: {error}");
    }
    // The ends of each range are in it.
    for element in [
        r#"ui.text { "x", size = 6 }"#,
        r#"ui.text { "x", size = 96 }"#,
        r#"ui.text { "x", style = { line_height = 0.8 } }"#,
        r#"ui.text { "x", style = { line_height = 3 } }"#,
    ] {
        assert!(view(element).is_ok(), "{element}");
    }
}

#[test]
fn a_rule_out_of_range_is_a_problem_of_the_stylesheet() {
    for (rules, said) in [
        (
            "text = { size = 4 }",
            "a text size in pixels is from 6 to 96",
        ),
        ("markdown = { line_height = 0.5 }", "expected 0.8 to 3"),
    ] {
        let dir = app(&[("probe", "return mod { view = function() return 'x' end }")]);
        write(
            dir.path(),
            "style.luau",
            &format!("return style {{ rules = {{ {rules} }} }}"),
        );
        let workspace = Workspace::open(dir.path(), false);
        let problems = format!("{:?}", workspace.problems());
        assert!(problems.contains(said), "{rules}: {problems}");
    }
}

#[test]
fn the_schema_says_size_takes_a_step_or_pixels() {
    let schema = crate::schema();
    let text = schema.element("text").unwrap();
    let size = text.keys.iter().find(|key| key.name == "size").unwrap();
    let KeyType::OneOf(kinds) = &size.kind else {
        panic!("{:?}", size.kind);
    };
    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, KeyType::Tokens(set) if set.name == "TextSize"))
    );
    assert!(kinds.iter().any(|kind| matches!(kind, KeyType::Number {
        min: Some(6.0),
        max: Some(96.0)
    })));
    assert!(crate::style::STYLE_KEYS.contains(&"line_height"));
    let markdown = schema.element("markdown").unwrap();
    assert!(markdown.keys.iter().any(|key| key.name == "size"));
}
