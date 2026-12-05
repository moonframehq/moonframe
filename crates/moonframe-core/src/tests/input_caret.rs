use {super::*, crate::Caret};

#[test]
fn a_field_takes_a_caret_at_either_end_or_some_bytes_in() {
    let caret = |value: &str| {
        let source = format!(
            "return mod {{ view = function() return ui.input {{ value = 'héllo', caret = {value} }} end }}"
        );
        match view_of(&source) {
            Ok(Node::Input(input)) => Ok(input.caret),
            Ok(_) => panic!("expected an input"),
            Err(error) => Err(error),
        }
    };
    assert_eq!(caret("'end'"), Ok(Some(Caret::End)));
    assert_eq!(caret("'start'"), Ok(Some(Caret::Start)));
    assert_eq!(caret("3"), Ok(Some(Caret::At(3))));
    assert_eq!(caret("nil"), Ok(None));
    for bad in ["'middle'", "-1", "1.5"] {
        assert!(caret(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_caret_lands_on_a_character_inside_the_text() {
    let text = "héllo";
    assert_eq!(Caret::Start.offset(text), 0);
    assert_eq!(Caret::End.offset(text), text.len());
    // Inside the two bytes of `é`, it moves back before it.
    assert_eq!(Caret::At(2).offset(text), 1);
    assert_eq!(Caret::At(3).offset(text), 3);
    assert_eq!(Caret::At(99).offset(text), text.len());
}

#[test]
fn a_caret_may_select_a_range_and_a_field_walk_its_placeholders() {
    let read = |keys: &str| {
        let source = format!(
            "return mod {{ view = function() return ui.input {{ value = 'héllo', {keys} }} end }}"
        );
        match view_of(&source) {
            Ok(Node::Input(input)) => Ok(input),
            Ok(_) => panic!("expected an input"),
            Err(error) => Err(error),
        }
    };
    assert_eq!(
        read("caret = { 1, 4 }").unwrap().caret,
        Some(Caret::Range(1, 4))
    );
    assert!(read("placeholders = true").unwrap().placeholders);
    assert!(!read("").unwrap().placeholders);
    for bad in ["{ 1 }", "{ 1, 2, 3 }", "{ -1, 2 }", "{ 1.5, 2 }"] {
        let error = read(&format!("caret = {bad}")).unwrap_err();
        assert!(
            error.contains("a range is { start, end }") || error.contains("caret"),
            "{bad}: {error}"
        );
    }
    // In order, within the text and on characters' edges.
    let text = "héllo";
    assert_eq!(Caret::Range(4, 1).range(text), 1..4);
    assert_eq!(
        Caret::Range(0, 2).range(text),
        0..1,
        "inside `é`, back before it"
    );
    assert_eq!(Caret::Range(3, 99).range(text), 3..text.len());
    assert_eq!(Caret::Range(1, 4).offset(text), 4);
    assert_eq!(Caret::End.range(text), text.len()..text.len());
}
