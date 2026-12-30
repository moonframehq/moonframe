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
fn remote_carets_do_not_move_the_local_selection() {
    let input = read("remote_carets = { 0, 8 }").unwrap();
    assert_eq!(input.remote_carets, [0, 8]);
    assert!(input.caret.is_none());
    assert!(read("remote_carets = { -1 }").is_err());
    assert!(read("remote_carets = table.create(33, 1)").is_err());
    assert!(view_of("return mod { view = function() return ui.input { secret = true, remote_carets = { 1 } } end }").is_err());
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

#[test]
fn a_drop_inside_a_mark_goes_to_its_nearer_edge() {
    // `[é]` is bytes 1 to 5 and `[b]`, touching it, 5 to 8.
    let input = read("marks = { { 2, 4 }, { 5, 7 } }").unwrap();
    let lands: Vec<usize> = (0..=9)
        .map(|at| input.drop_offset("a[é][b]cd", at))
        .collect();
    assert_eq!(lands, [0, 1, 1, 1, 5, 5, 5, 8, 8, 9]);
}

#[test]
fn a_drop_inside_marks_that_overlap_splits_neither() {
    // Together they are bytes 1 to 8; the third only touches them.
    let input = read("marks = { { 4, 8 }, { 2, 6 }, { 9, 10 } }").unwrap();
    let lands: Vec<usize> = (0..=10)
        .map(|at| input.drop_offset("0123456789", at))
        .collect();
    assert_eq!(lands, [0, 1, 1, 1, 1, 8, 8, 8, 8, 8, 10]);
}
