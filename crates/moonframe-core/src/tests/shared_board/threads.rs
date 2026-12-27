//! What agents say about the shapes of a board: its pins, card and list.

use super::*;

/// Thread 1, about `about`, as the provider tells it.
fn thread(state: &str, about: &str, more: &str) -> String {
    format!(
        r#"{{ board = {{ id = "flow", state = "ready", since = 3, revision = 3, items = {{}}, removed = {{}},
            all_threads = {{ 1 }}, threads = {{ {{ thread = 1, page = "p", about = {{ {about} }},
            title = "Hold or pack", state = "{state}", choices = {{ {more} }}, said = {{
            {{ by = "app/window-1~main-agent", text = "It can take an hour." }},
            {{ by = "app/window-2~helper-9", text = "Then pack later." }} }} }} }} }} }}"#
    )
}

/// `name` of the canvas of the first window, as Luau.
fn canvas(ws: &Workspace, name: &str) -> String {
    fn find(node: &Node) -> Option<&Data> {
        match node {
            Node::View(view) => Some(&view.props),
            Node::Stack(stack) => stack.children.iter().find_map(find),
            _ => None,
        }
    }
    let props = find(ws.slot(ONE).unwrap().view().unwrap()).unwrap();
    props
        .get(name)
        .map(|value| value.to_luau_line(1_000))
        .unwrap_or_default()
}

/// Where the card floats, from the board's left and top.
fn card(ws: &Workspace) -> (Option<f32>, Option<f32>, Option<f32>) {
    fn find(node: &Node) -> Option<&crate::node::Stack> {
        let Node::Stack(stack) = node else {
            return None;
        };
        if stack.frame.float.is_some() {
            return Some(stack);
        }
        stack.children.iter().find_map(find)
    }
    let float = find(ws.slot(ONE).unwrap().view().unwrap())
        .unwrap()
        .frame
        .float
        .unwrap();
    (float.left, float.top, float.bottom)
}

/// Where the canvas says the shapes of thread 1 are, in a view of 800 by 600.
fn spots(x: i64, y: i64) -> String {
    format!(
        r#"{{ spots = {{ id = "1", x = {x}, y = {y}, w = 200, h = 50, width = 800, height = 600 }} }}"#
    )
}

#[test]
fn a_thread_is_pinned_to_its_shapes_and_opens_beside_them() {
    let (_dir, mut ws) = shown();
    assert!(!look(&ws, "window-1").contains("Threads"));
    assert_eq!(canvas(&ws, "pins"), "");
    hear(&mut ws, ONE, &thread("open", r#""a", "b""#, ""));
    assert!(look(&ws, "window-1").contains("Threads: 1"));
    assert!(!look(&ws, "window-2").contains("Threads"));
    let pins = canvas(&ws, "pins");
    assert!(
        pins.contains(r#""a""#) && pins.contains(r#""accent""#),
        "{pins}"
    );
    assert_eq!(canvas(&ws, "pinned"), "");

    tell(&mut ws, ONE, r#"{ pin = "1" }"#);
    assert_eq!(canvas(&ws, "pinned"), r#""1""#);
    assert!(canvas(&ws, "highlight").contains(r#""b""#));
    let text = look(&ws, "window-1");
    for part in [
        "Hold or pack",
        "Another chat's agent 1",
        "Another chat's helper 2",
    ] {
        // The provider did not say whose window this is.
        assert!(text.contains(part), "{part}: {text}");
    }
    // Out of sight until the canvas says where they are, and as they move.
    assert!(card(&ws).0.unwrap() < -1_000.0);
    tell(&mut ws, ONE, &spots(300, 60));
    assert_eq!(card(&ws), (Some(250.0), Some(122.0), None));
    tell(&mut ws, ONE, r#"{ spots = { id = "1" } }"#);
    assert!(card(&ws).0.unwrap() < -1_000.0);
    // Picked in the list while it is open, it is asked for anew.
    let first = canvas(&ws, "pinned_seq");
    tell(&mut ws, ONE, "{ thread = 1 }");
    assert_ne!(canvas(&ws, "pinned_seq"), first);
    // Over them when there is no room under, and never past the edge.
    tell(&mut ws, ONE, &spots(700, 500));
    assert_eq!(card(&ws), (Some(492.0), None, Some(116.0)));
    tell(&mut ws, ONE, &spots(300, 900));
    assert!(card(&ws).0.unwrap() < -1_000.0);

    tell(&mut ws, ONE, r#"{ pin = "1" }"#);
    assert_eq!(canvas(&ws, "pinned"), "");
    assert!(!look(&ws, "window-1").contains("take an hour"));
}

#[test]
fn the_user_picks_or_writes_once_and_settles() {
    let (_dir, mut ws) = shown();
    let yours = thread("yours", r#""a""#, r#""Hold", "Pack""#);
    hear(&mut ws, ONE, &yours);
    assert!(look(&ws, "window-1").contains("Threads: 1 for you"));
    tell(&mut ws, ONE, "{ thread = 1 }");
    assert!(look(&ws, "window-1").contains("Pack"));
    sent(&mut ws);
    tell(&mut ws, ONE, r#"{ say = 1, value = "  " }"#);
    assert!(sent(&mut ws).is_empty());
    // Pressed twice, it is said once.
    for _ in 0..2 {
        tell(&mut ws, ONE, r#"{ say = 1, text = "Hold" }"#);
    }
    let told = sent(&mut ws);
    assert_eq!(told.len(), 1, "{told:?}");
    for part in ["note", "thread = 1", r#"text = "Hold""#, r#"id = "1-1""#] {
        assert!(told[0].1.contains(part), "{part}: {told:?}");
    }
    hear(&mut ws, ONE, r#"{ noted = { id = "1-1", asking = true } }"#);
    assert!(look(&ws, "window-1").contains("the app asks you to confirm"));
    tell(&mut ws, ONE, r#"{ say = 1, text = "Pack" }"#);
    assert!(sent(&mut ws).is_empty(), "one at a time");
    hear(
        &mut ws,
        ONE,
        r#"{ noted = { id = "1-1", error = "thread 1 is settled" } }"#,
    );
    let text = look(&ws, "window-1");
    assert!(text.contains("Thread 1 is settled.") && !text.contains("asks you to confirm"));
    tell(&mut ws, ONE, "{ settle = 1 }");
    assert!(sent(&mut ws)[0].1.contains("settle = true"));
    hear(&mut ws, ONE, r#"{ noted = { id = "1-2" } }"#);
    hear(&mut ws, ONE, &thread("settled", r#""a""#, ""));
    // Its pin goes as the user closes it; the list still has it.
    assert!(canvas(&ws, "pins").contains(r#""a""#));
    tell(&mut ws, ONE, r#""close-thread""#);
    assert!(!canvas(&ws, "pins").contains(r#""a""#));
    tell(&mut ws, ONE, r#""threads""#);
    assert!(look(&ws, "window-1").contains("Hold or pack"));
}

#[test]
fn one_whose_shapes_went_is_read_from_the_list_and_drawing_goes_on() {
    let (_dir, mut ws) = shown();
    hear(&mut ws, ONE, &thread("open", r#""gone""#, ""));
    tell(&mut ws, ONE, "{ thread = 1 }");
    assert_eq!(canvas(&ws, "pinned"), "");
    // In the corner, as no canvas will say where they are.
    assert_eq!(card(&ws), (None, Some(8.0), None));
    sent(&mut ws);
    tell(
        &mut ws,
        ONE,
        r#"{ moved = { { id = "a", x = 70, y = 9 } } }"#,
    );
    assert!(sent(&mut ws)[0].1.contains("change"));
    // So is one whose page is gone, on whichever page shows.
    let page = r#"{ id = "q", kind = "page", order = "9", fields = { title = "Two" } }"#;
    hear(&mut ws, ONE, &news(4, page, r#""p", "a", "b""#));
    assert!(look(&ws, "window-1").contains("Hold or pack"));
    assert_eq!(card(&ws), (None, Some(8.0), None));
    // Dropped to make room for another.
    let none = r#"{ board = { id = "flow", state = "ready", since = 4, revision = 5, items = {},
        removed = {}, threads = {}, all_threads = {} } }"#;
    hear(&mut ws, ONE, none);
    assert!(!look(&ws, "window-1").contains("Hold or pack"));
}
