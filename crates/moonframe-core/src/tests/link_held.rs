use {
    super::*,
    crate::{Held, Markdown},
};

#[test]
fn a_document_or_markdown_says_what_a_links_click_was_made_of() {
    match view_of(
        "return mod { view = function() return ui.markdown { text = 'x', link = 'open', held = true } end }",
    ) {
        Ok(Node::Markdown(markdown)) => assert!(markdown.held),
        other => panic!("expected markdown: {other:?}"),
    }
    match view_of(
        "return mod { view = function() return ui.document { html = '<p>x</p>', link = 'open', held = true } end }",
    ) {
        Ok(Node::Document(document)) => assert!(document.held),
        other => panic!("expected a document: {other:?}"),
    }
    for source in [
        "return mod { view = function() return ui.markdown { text = 'x', held = true } end }",
        "return mod { view = function() return ui.document { html = '<p>x</p>', held = true } end }",
    ] {
        let error = view_of(source).unwrap_err();
        assert!(error.contains("`held` goes with `link`"), "{error}");
    }
}

#[test]
fn a_held_links_message_has_the_keys_held_and_its_clicks() {
    let alt = Held {
        alt: true,
        ..Held::default()
    };
    let msg = Markdown::clicked(&Data::from("open"), "https://acme.example/", alt, 1);
    let Data::Map(fields) = msg else {
        panic!("a table");
    };
    assert_eq!(fields.get("msg"), Some(&Data::from("open")));
    assert_eq!(
        fields.get("url"),
        Some(&Data::from("https://acme.example/"))
    );
    assert_eq!(fields.get("alt"), Some(&Data::Bool(true)));
    assert_eq!(fields.get("shift"), None);
    assert_eq!(fields.get("clicks"), Some(&Data::Integer(1)));
    // A key press on a focused link, nothing held.
    let pressed = Markdown::clicked(&Data::from("open"), "#", Held::default(), 0);
    let Data::Map(fields) = pressed else {
        panic!("a table");
    };
    assert_eq!(fields.get("clicks"), Some(&Data::Integer(0)));
    assert_eq!(fields.len(), 3, "{fields:?}");
}
