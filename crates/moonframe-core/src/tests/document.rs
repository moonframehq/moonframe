use {
    super::*,
    crate::{Document, DocumentScroll, DocumentScrollTo, DocumentSource},
};

fn document(keys: &str) -> Result<Document, String> {
    let source =
        format!(r#"return mod {{ view = function() return ui.document {{ {keys} }} end }}"#);
    match view_of(&source)? {
        Node::Document(document) => Ok(document),
        other => panic!("expected a document, got {other:?}"),
    }
}

#[test]
fn a_document_takes_its_html_or_a_file_and_the_messages_it_sends() {
    let shown = document(r#"html = "<h1>acme</h1>", link = "link", scroll = { at = 1 }"#).unwrap();
    assert_eq!(shown.id, "document");
    assert_eq!(shown.source, DocumentSource::Html("<h1>acme</h1>".into()));
    assert_eq!(shown.link, Some(Data::from("link")));
    assert!(shown.scroll.is_some() && shown.select.is_none() && !shown.editable);
    let file = document(r#"id = "brief", src = "notes/acme.html", editable = true, change = "edited", done = "done""#)
        .unwrap();
    assert_eq!(file.id, "brief");
    assert_eq!(file.source, DocumentSource::File("notes/acme.html".into()));
    assert!(file.editable && file.change.is_some() && file.done.is_some());
    // The HTML is its main value.
    let positional =
        view_of(r#"return mod { view = function() return ui.document "<p>acme</p>" end }"#);
    assert!(matches!(
        positional,
        Ok(Node::Document(Document {
            source: DocumentSource::Html(_),
            ..
        }))
    ));
}

#[test]
fn a_document_needs_one_source() {
    let neither = document(r#"link = "link""#).unwrap_err();
    assert!(neither.contains("`html`"), "{neither}");
    let both = document(r#"html = "<p></p>", src = "a.html""#).unwrap_err();
    assert!(both.contains("not both"), "{both}");
}

#[test]
fn a_document_scrolls_to_a_y_or_an_id() {
    let to = |keys: &str| {
        document(&format!(r#"html = "<p></p>", scroll_to = {keys}"#)).map(|d| d.scroll_to)
    };
    let asked = |to, seq| Ok(Some(DocumentScrollTo { to, seq }));
    assert_eq!(to("480"), asked(DocumentScroll::Y(480.0), Data::Nil));
    assert_eq!(
        to(r#""part-2""#),
        asked(DocumentScroll::Id("part-2".into()), Data::Nil)
    );
    assert_eq!(
        to(r#"{ id = "part-2", seq = 3 }"#),
        asked(DocumentScroll::Id("part-2".into()), Data::Integer(3))
    );
    assert_eq!(to("{ y = 12 }"), asked(DocumentScroll::Y(12.0), Data::Nil));
    for (bad, said) in [
        ("-1", "from 0"),
        (r#""""#, "an element's id"),
        (r#"{ y = 1, id = "a" }"#, "not both"),
        ("{ seq = 1 }", "takes `y`"),
        ("true", "expected points"),
    ] {
        let error = to(bad).unwrap_err();
        assert!(error.contains(said), "{bad}: {error}");
    }
}

#[test]
fn a_document_finds_as_markdown_does() {
    let read =
        document(r#"html = "<p></p>", find = "acme", find_index = 2, found = "found""#).unwrap();
    assert_eq!(read.find.as_deref(), Some("acme"));
    assert_eq!(read.find_index, Some(2));
    assert_eq!(read.found, Some(Data::from("found")));
    for bad in ["0", "1.5", "-1"] {
        let error = document(&format!(r#"html = "<p></p>", find_index = {bad}"#)).unwrap_err();
        assert!(error.contains("a match's number, from 1"), "{bad}: {error}");
    }
    let long = "a".repeat(257);
    let error = document(&format!(r#"html = "<p></p>", find = "{long}""#)).unwrap_err();
    assert!(error.contains("up to 256 bytes"), "{error}");
    assert!(document(&format!(r#"html = "<p></p>", find = "{}""#, &long[1..])).is_ok());
}

#[test]
fn a_document_hands_back_the_app_keys_it_lists() {
    let keys = |list: &str| {
        document(&format!(r#"html = "<p></p>", app_keys = {list}"#)).map(|d| d.app_keys)
    };
    assert_eq!(keys("{}"), Ok(Vec::new()));
    assert_eq!(
        document(r#"html = "<p></p>""#).unwrap().app_keys,
        Vec::new()
    );
    let read = keys(r#"{ "/", "?", "escape", "alt-down", "shift-j" }"#).unwrap();
    let names: Vec<(&str, bool, bool)> = read
        .iter()
        .map(|chord| (chord.key.as_str(), chord.alt, chord.shift))
        .collect();
    assert_eq!(names, [
        ("/", false, false),
        ("?", false, false),
        ("escape", false, false),
        ("down", true, false),
        ("j", false, true),
    ]);
    for (bad, said) in [
        (r#"{ "hyper-k" }"#, "unknown modifier"),
        (r#"{ "J" }"#, "shift-j"),
        (r#"{ "nope" }"#, "unknown key"),
        (r#"{ "cmd-k" }"#, "ctrl, cmd or secondary"),
        (r#"{ "ctrl-/" }"#, "ctrl, cmd or secondary"),
        (r#"{ "secondary-f" }"#, "ctrl, cmd or secondary"),
        (r#"{ "/", "/" }"#, "the same key"),
        (r#"{ 1 }"#, "key name"),
        (r#""/""#, "expected a list"),
    ] {
        let error = keys(bad).unwrap_err();
        assert!(error.contains(said), "{bad}: {error}");
    }
    // Each problem says which key it is.
    let error = keys(r#"{ "/", "nope" }"#).unwrap_err();
    assert!(error.contains("app_keys[2]"), "{error}");
}
