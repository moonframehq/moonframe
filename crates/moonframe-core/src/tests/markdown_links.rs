//! A `ui.markdown`'s text color (`tone`, as a `ui.text`'s) and the
//! `markdown-link` part its links take, at rest and under the pointer.

use super::*;

#[test]
fn a_markdown_takes_a_tone() {
    let source = r#"return mod { view = function()
        return ui.markdown { "A [note](acme:notes/1)", tone = "muted" } end }"#;
    let Ok(Node::Markdown(markdown)) = view_of(source) else {
        panic!("expected a markdown");
    };
    assert_eq!(markdown.tone, Some(crate::Tone::Muted));
    let plain = r#"return mod { view = function() return ui.markdown "x" end }"#;
    let Ok(Node::Markdown(markdown)) = view_of(plain) else {
        panic!("expected a markdown");
    };
    assert_eq!(markdown.tone, None);
    let bad = r#"return mod { view = function() return ui.markdown { "x", tone = "loud" } end }"#;
    assert!(view_of(bad).is_err());
}

#[test]
fn a_markdown_takes_the_color_of_its_rules_and_style() {
    let source = r#"return mod {
      styles = { [".quiet"] = { color = "muted-foreground" } },
      view = function()
        return ui.column {
          ui.markdown { "Ruled", class = "quiet" },
          ui.markdown { "Inline", style = { color = "danger" } },
        }
      end,
    }"#;
    let dir = app(&[("notes", source)]);
    let workspace = Workspace::open(dir.path(), false);
    let slot = workspace.slot("notes").unwrap();
    let Some(Node::Stack(column)) = slot.view() else {
        panic!("no stack");
    };
    let color = |node: &Node| {
        let Node::Markdown(markdown) = node else {
            panic!("expected a markdown");
        };
        let style = workspace
            .stylesheet()
            .resolve(Part::Markdown, &markdown.look, false, slot.rules())
            .base;
        style.color.map(|color| color.paint)
    };
    assert_eq!(
        color(&column.children[0]),
        Some(Paint::Token(Token::MutedForeground))
    );
    assert_eq!(
        color(&column.children[1]),
        Some(Paint::Token(Token::Danger))
    );
}

#[test]
fn markdown_links_take_their_part_and_its_hover() {
    let source = r#"return mod {
      styles = {
        ["markdown-link"] = { color = "foreground", border_color = "foreground/30" },
        ["markdown-link:hover"] = { background = "muted", border_color = "accent" },
      },
      view = function() return ui.markdown "See [the notes](acme:notes)" end,
    }"#;
    let dir = app(&[("notes", source)]);
    write(
        dir.path(),
        "style.luau",
        r#"return style { rules = { ["markdown-link:hover"] = { color = "accent" } } }"#,
    );
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let slot = workspace.slot("notes").unwrap();
    let link = workspace.stylesheet().resolve(
        Part::MarkdownLink,
        &crate::Look::default(),
        false,
        slot.rules(),
    );
    assert_eq!(
        link.base.color,
        Some(Color {
            paint: Paint::Token(Token::Foreground),
            alpha: 1.0
        })
    );
    assert_eq!(
        link.base.border_color,
        Some(Color {
            paint: Paint::Token(Token::Foreground),
            alpha: 0.3
        })
    );
    // The mod's hover and the stylesheet's layer, the stylesheet's on top.
    assert_eq!(
        link.hover.background.map(|color| color.paint),
        Some(Paint::Token(Token::Muted))
    );
    assert_eq!(
        link.hover.border_color.map(|color| color.paint),
        Some(Paint::Token(Token::Accent))
    );
    assert_eq!(
        link.hover.color.map(|color| color.paint),
        Some(Paint::Token(Token::Accent))
    );
    // Another mod's links keep the default: only the app's hover color.
    let plain = workspace.stylesheet().resolve(
        Part::MarkdownLink,
        &crate::Look::default(),
        false,
        &Rules::default(),
    );
    assert_eq!(plain.base, crate::Style::default());
    assert_eq!(plain.hover.background, None);
}

#[test]
fn a_link_without_an_underline_says_border_none() {
    let source = r#"return mod {
      styles = { ["markdown-link"] = { border = "none" } },
      view = function() return ui.markdown "[a](acme:notes)" end,
    }"#;
    let dir = app(&[("notes", source)]);
    let workspace = Workspace::open(dir.path(), false);
    let slot = workspace.slot("notes").unwrap();
    let link = workspace.stylesheet().resolve(
        Part::MarkdownLink,
        &crate::Look::default(),
        false,
        slot.rules(),
    );
    assert_eq!(link.base.border, Some(Border::None));
}
