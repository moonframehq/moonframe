//! `reach_end` on a scrolling column, list and pane: a notes page asking for
//! older notes as its end comes within reach.

use {
    super::*,
    crate::{ReachEnd, schema},
};

fn more(to: Option<&str>, within: Option<f32>) -> ReachEnd {
    ReachEnd {
        msg: Data::from("more"),
        to: to.map(str::to_owned),
        within,
    }
}

fn column_reach(source: &str) -> Option<ReachEnd> {
    let Node::Stack(stack) = view_of(source).unwrap() else {
        panic!("expected a column");
    };
    stack.ends.and_then(|ends| ends.reach_end)
}

#[test]
fn a_scrolling_column_keeps_its_reach_end_with_to_and_within() {
    let notes = r#"return mod { view = function() return ui.column { scroll = true,
        reach_end = "more", reach_end_within = 400, to = "acme:notes", "a" } end }"#;
    assert_eq!(
        column_reach(notes),
        Some(more(Some("acme:notes"), Some(400.)))
    );
    let plain = r#"return mod { view = function() return ui.column { scroll = true,
        reach_end = "more", "a" } end }"#;
    assert_eq!(column_reach(plain), Some(more(None, None)));
    // A table message is kept as it is.
    let table = r#"return mod { view = function() return ui.row { scroll = true,
        reach_end = { load = "older" }, "a" } end }"#;
    assert_eq!(
        column_reach(table).map(|reach| reach.msg),
        Some(Data::Map([("load".to_owned(), Data::from("older"))].into()))
    );
    // Without it, a scrolling column has no ends, as before.
    let none = r#"return mod { view = function() return ui.column { scroll = true, "a" } end }"#;
    assert_eq!(column_reach(none), None);
}

#[test]
fn reach_end_needs_a_container_that_scrolls_and_within_needs_reach_end() {
    for (element, key, error) in [
        ("ui.column", "reach_end = 'more'", "give it `scroll`"),
        (
            "ui.hsplit { ui.pane",
            "reach_end = 'more'",
            "give it `scroll`",
        ),
        (
            "ui.hsplit { ui.pane",
            "scroll = true, to = 'acme:notes'",
            "goes with a `reach_end`",
        ),
        (
            "ui.column",
            "scroll = true, reach_end_within = 40",
            "give it `reach_end`",
        ),
        (
            "ui.column",
            "scroll = true, reach_end = 'more', reach_end_within = -1",
            "reach_end_within",
        ),
    ] {
        let close = if element.contains('{') {
            "} }"
        } else {
            "}"
        };
        let source = format!(
            "return mod {{ view = function() return {element} {{ {key}, 'a' {close} end }}"
        );
        let found = view_of(&source).unwrap_err();
        assert!(found.contains(error), "{key}: {found}");
    }
}

#[test]
fn a_list_and_a_pane_keep_their_reach_end() {
    let list = r#"return mod { view = function() return ui.list {
        count = 5, row_height = 24, reach_end = "more", reach_end_within = 80,
        to = "acme:notes", row = function(i) return ui.text { `note {i}` } end,
    } end }"#;
    let Node::List(list) = view_of(list).unwrap() else {
        panic!("expected a list");
    };
    let ends = list.ends.expect("list ends kept");
    assert_eq!(ends.reach_end, Some(more(Some("acme:notes"), Some(80.))));
    assert_eq!((ends.at_end, ends.scroll_end), (None, None));

    let pane = r#"return mod { view = function() return ui.hsplit {
        ui.pane { scroll = true, reach_end = "more", to = "acme:notes", ui.text { "a" } },
        ui.pane { ui.text { "b" } },
    } end }"#;
    let Node::Split(split) = view_of(pane).unwrap() else {
        panic!("expected a split");
    };
    assert_eq!(
        split.panes[0].reach_end.as_deref(),
        Some(&more(Some("acme:notes"), None))
    );
    assert_eq!(split.panes[1].reach_end, None);
}

#[test]
fn the_schema_lists_reach_end_where_it_applies() {
    let doc = schema();
    for element in ["row", "column", "list", "pane"] {
        let found = doc
            .elements
            .iter()
            .find(|el| el.name == element)
            .unwrap_or_else(|| panic!("{element} in the schema"));
        for key in ["reach_end", "reach_end_within"] {
            assert!(
                found.keys.iter().any(|k| k.name == key),
                "{element} schema missing `{key}`"
            );
        }
    }
}
