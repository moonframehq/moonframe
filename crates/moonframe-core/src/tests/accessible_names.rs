use super::*;

/// The view of a mod drawing `view`, read with no problem.
fn drawn(view: &str) -> Node {
    let source = format!("return mod {{ view = function() return {view} end }}");
    let dir = app(&[("names", &source)]);
    let workspace = Workspace::open(dir.path(), false);
    let slot = workspace.slot("names").unwrap();
    assert_eq!(slot.error().map(ToString::to_string), None);
    slot.view().unwrap().clone()
}

fn children(node: &Node) -> &[Node] {
    let Node::Stack(stack) = node else {
        panic!("expected a stack");
    };
    &stack.children
}

#[test]
fn an_icon_only_button_is_named_by_its_tooltip_then_its_icon() {
    let view = drawn(
        r#"ui.row {
          ui.button { icon = "plus", tooltip = "New tab", msg = "new" },
          ui.button { icon = "plus", msg = "new" },
          ui.button { "Save", tooltip = "Save the file", msg = "save" },
          ui.button { icon = "x", tooltip = "Close", accessibility_label = "Close tab", msg = "close" },
        }"#,
    );
    let names: Vec<String> = children(&view)
        .iter()
        .map(|node| match node {
            Node::Button(button) => button.accessible_name(),
            _ => panic!("expected a button"),
        })
        .collect();
    assert_eq!(names, ["New tab", "plus", "Save", "Close tab"]);
}

#[test]
fn a_clickable_stack_is_named_by_its_label_its_tooltip_or_the_words_inside() {
    let view = drawn(
        r#"ui.column {
          ui.row { msg = "send", tooltip = "Send (Enter)", ui.icon "arrow-up" },
          ui.row { msg = "pick", ui.text "Week", ui.row { ui.badge "3" } },
          ui.column { msg = "open", tooltip = "Open", accessibility_label = "Open node build", ui.text "build" },
          ui.row { copy = "abc", ui.text "Copy" },
          ui.row { ui.text "Plain" },
          ui.row { msg = "open", ui.panel { ui.text "Inbox" } },
        }"#,
    );
    let stacks: Vec<(bool, String)> = children(&view)
        .iter()
        .map(|node| match node {
            Node::Stack(stack) => (stack.clickable(), stack.accessible_name()),
            _ => panic!("expected a stack"),
        })
        .collect();
    assert_eq!(stacks, [
        (true, "Send (Enter)".to_owned()),
        (true, "Week 3".to_owned()),
        (true, "Open node build".to_owned()),
        (true, "Copy".to_owned()),
        (false, "Plain".to_owned()),
        (true, "Inbox".to_owned()),
    ]);
}

#[test]
fn an_item_is_named_by_its_label_unless_given_one() {
    let view = drawn(
        r#"ui.column {
          ui.item { "Inbox", msg = "inbox" },
          ui.item { "3", accessibility_label = "3 unread", msg = "unread" },
        }"#,
    );
    let names: Vec<String> = children(&view)
        .iter()
        .map(|node| match node {
            Node::Item(item) => item.accessible_name(),
            _ => panic!("expected an item"),
        })
        .collect();
    assert_eq!(names, ["Inbox", "3 unread"]);
}
