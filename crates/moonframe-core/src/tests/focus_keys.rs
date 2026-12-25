use super::*;

#[test]
fn a_row_or_column_keeps_its_keys() {
    let source = r#"return mod { view = function()
      return ui.column { keys = { left = "dismiss", right = { keep = true } }, "card" } end }"#;
    let Ok(Node::Stack(column)) = view_of(source) else {
        panic!("no column");
    };
    assert_eq!(column.keys.0.len(), 2);
    assert_eq!(column.keys.0[0].1, Data::from("dismiss"));
    // Named as overlays name them, so a letter is one too: the host offers
    // it only while no text field or terminal has focus.
    let letters = r#"return mod { view = function()
      return ui.row { keys = { j = "down", ["/"] = "find" }, once = { "/" }, "x" } end }"#;
    assert!(view_of(letters).is_ok());
    let unknown =
        r#"return mod { view = function() return ui.row { keys = { jj = "down" }, "x" } end }"#;
    assert!(view_of(unknown).is_err());
}
