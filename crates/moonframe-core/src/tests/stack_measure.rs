use super::*;

#[test]
fn a_scrolling_stack_takes_measure_and_sends_it_where_to_says() {
    let measured = |source: &str| {
        let Node::Stack(stack) = view_of(source).unwrap() else {
            panic!("expected a row");
        };
        stack.measure
    };
    let own = r#"return mod { view = function() return ui.row { scroll = true, measure = { strip = true }, "a" } end }"#;
    let Some(Action::Send {
        to: None,
        msg: Data::Map(msg),
    }) = measured(own)
    else {
        panic!("measure kept")
    };
    assert_eq!(msg.get("strip"), Some(&Data::Bool(true)));
    let other = r#"return mod { view = function() return ui.row { scroll = "x", scrollbar = false, measure = "pills", to = "news", "a" } end }"#;
    assert!(matches!(measured(other), Some(Action::Send { to: Some(to), .. }) if to == "news"));
    let none = r#"return mod { view = function() return ui.row { scroll = true, "a" } end }"#;
    assert_eq!(measured(none), None);
}

#[test]
fn measure_needs_a_stack_that_scrolls() {
    let still =
        r#"return mod { view = function() return ui.column { measure = "list", "a" } end }"#;
    let error = view_of(still).unwrap_err();
    assert!(
        error.contains("measure") && error.contains("scroll"),
        "{error}"
    );
}

#[test]
fn only_a_row_that_neither_wraps_nor_scrolls_takes_fit() {
    let read = |element: &str| {
        view_of(&format!(
            "return mod {{ view = function() return {element} end }}"
        ))
    };
    let Node::Stack(stack) = read("ui.row { fit = 'one', 'long', 'l' }").unwrap() else {
        panic!("expected a row");
    };
    assert_eq!(stack.fit, Some(crate::RowFit::One));
    // Read as its widest version, not as every one of them.
    assert_eq!(stack.read().len(), 1);
    for element in [
        "ui.column { fit = 'all', 'a' }",
        "ui.row { fit = 'all', wrap = true, 'a' }",
        "ui.row { fit = 'all', scroll = true, 'a' }",
        "ui.row { fit = 'some', 'a' }",
    ] {
        let error = read(element).unwrap_err();
        assert!(error.contains("fit"), "{element}: {error}");
    }
}

#[test]
fn a_clickable_element_is_named_by_one_version_of_what_it_holds() {
    let name = |element: &str| {
        let source = format!("return mod {{ view = function() return {element} end }}");
        let Node::Stack(stack) = view_of(&source).unwrap() else {
            panic!("expected a row");
        };
        stack.accessible_name()
    };
    let versions = "fit = 'one', 'Claude 42% 5h', 'Claude 42%', '42%'";
    assert_eq!(
        name(&format!("ui.row {{ msg = 'open', {versions} }}")),
        "Claude 42% 5h"
    );
    assert_eq!(
        name(&format!(
            "ui.row {{ msg = 'open', ui.row {{ {versions} }}, 'Codex' }}"
        )),
        "Claude 42% 5h Codex"
    );
}
