#![allow(clippy::single_range_in_vec_init)]

use super::*;

fn read(keys: &str) -> Result<crate::Input, String> {
    let source = format!(
        "return mod {{ view = function() return ui.input {{ multiline = true, value = 'Hi @Zoë!', {keys} }} end }}"
    );
    match view_of(&source) {
        Ok(Node::Input(input)) => Ok(input),
        Ok(_) => panic!("expected an input"),
        Err(error) => Err(error),
    }
}

#[test]
fn a_field_takes_marks_as_a_text_does() {
    let input = read("marks = { { 4, 7 } }").unwrap();
    assert_eq!(input.marks, [vec![4, 7]]);
    assert!(read("").unwrap().marks.is_empty());
    for (bad, said) in [
        ("{ { 3 } }", "each mark is { start, end }"),
        ("{ { 0, 2 } }", "needs 1 <= start <= end"),
        ("{ { 5, 4 } }", "needs 1 <= start <= end"),
        ("'acme'", "marks"),
    ] {
        let error = read(&format!("marks = {bad}")).unwrap_err();
        assert!(error.contains(said), "{bad}: {error}");
    }
    let secret = view_of(
        "return mod { view = function() return ui.input { secret = true, marks = { { 1, 2 } } } end }",
    )
    .unwrap_err();
    assert!(secret.contains("a secret shows no marks"), "{secret}");
}

#[test]
fn marks_are_placed_in_the_text_the_field_holds() {
    let input = read("marks = { { 4, 7 }, { 1, 1 } }").unwrap();
    // Characters, not bytes: `ë` is two; in order.
    assert_eq!(input.mark_ranges("Hi @Zoë!"), [0..1, 3..8]);
    // The user typed ahead of the mod: the same positions in that text.
    assert_eq!(input.mark_ranges("Hi"), [0..1]);
    assert!(input.mark_ranges("").is_empty());
}
