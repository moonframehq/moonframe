//! `held = true` on a clickable element: its click's `msg` carries the keys
//! held.

use super::*;

fn view(element: &str) -> Result<Node, String> {
    let source = format!("return mod {{ view = function() return {element} end }}");
    let dir = app(&[("files", &source)]);
    let workspace = Workspace::open(dir.path(), false);
    let slot = workspace.slot("files").unwrap();
    match slot.error() {
        Some(error) => Err(error.to_string()),
        None => Ok(slot.view().cloned().unwrap()),
    }
}

#[test]
fn a_clickable_element_takes_held_and_a_text_does_not() {
    let Ok(Node::Stack(row)) = view(r#"ui.row { msg = "pick", held = true, ui.text "a" }"#) else {
        panic!("expected a row");
    };
    assert!(row.extras.held);
    let Ok(Node::Button(button)) = view(r#"ui.button { "Open", msg = "open" }"#) else {
        panic!("expected a button");
    };
    assert!(!button.extras.held);
    let error = view(r#"ui.text { "a", held = true }"#).unwrap_err();
    assert!(error.contains("held"), "{error}");
}

#[test]
fn the_keys_held_join_the_message_one_way_whatever_was_held() {
    let held = crate::Held {
        shift: true,
        ..crate::Held::default()
    };
    let field = |msg: &Data, key: &str| match msg {
        Data::Map(map) => map.get(key).cloned(),
        _ => None,
    };
    let picked = held.added_to(&Data::from("pick"));
    assert_eq!(field(&picked, "msg"), Some(Data::from("pick")));
    assert_eq!(field(&picked, "shift"), Some(Data::Bool(true)));
    assert_eq!(field(&picked, "cmd"), None);
    // Nothing held: still a table, so the mod reads it one way.
    let plain = crate::Held::default().added_to(&Data::from("pick"));
    assert_eq!(field(&plain, "msg"), Some(Data::from("pick")));
    let table = Data::Map([("id".to_owned(), Data::from("a"))].into());
    let picked = held.added_to(&table);
    assert_eq!(field(&picked, "id"), Some(Data::from("a")));
    assert_eq!(field(&picked, "shift"), Some(Data::Bool(true)));
}
