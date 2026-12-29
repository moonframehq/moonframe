use {super::*, crate::Stack};

fn stack(source: &str) -> Stack {
    let source = format!("return mod {{ view = function() return {source} end }}");
    match view_of(&source).unwrap() {
        Node::Stack(stack) => stack,
        other => panic!("expected a stack, not {other:?}"),
    }
}

#[test]
fn a_stack_flies_under_a_name_and_says_where_it_landed() {
    let fly = |source| stack(source).fly.map(|fly| *fly);
    let quiet = fly(r#"ui.row { fly = "card-1", "a" }"#).unwrap();
    assert_eq!((quiet.name.as_str(), quiet.landed), ("card-1", None));
    let own = fly(r#"ui.column { fly = "card-1", landed = "there", "a" }"#).unwrap();
    assert!(matches!(
        own.landed,
        Some(Action::Send { to: None, msg: Data::String(msg) }) if msg == "there"
    ));
    let other = fly(r#"ui.row { fly = "a", landed = { n = 1 }, to = "ask", "a" }"#).unwrap();
    assert!(matches!(other.landed, Some(Action::Send { to: Some(to), .. }) if to == "ask"));
    assert_eq!(fly(r#"ui.row { "a" }"#), None);
}

#[test]
fn landed_without_fly_is_a_mistake() {
    let view =
        view_of(r#"return mod { view = function() return ui.row { landed = "there", "a" } end }"#);
    let shown = format!("{view:?}");
    assert!(shown.contains("give it `fly`"), "{shown}");
}
