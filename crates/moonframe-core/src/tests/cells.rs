//! `ui.cells`: what it reads, and where its squares land.

use {super::*, crate::Cell};

fn view(cells: &str) -> Workspace {
    let source = format!("return mod {{ view = function() return ui.cells {{ {cells} }} end }}");
    let dir = app(&[("fleet", &source)]);
    Workspace::open(dir.path(), false)
}

fn squares(workspace: &Workspace) -> Vec<Cell> {
    let slot = workspace.slot("fleet").unwrap();
    assert_eq!(slot.error().map(ToString::to_string), None);
    let Some(Node::Cells(cells)) = slot.view() else {
        panic!("not a ui.cells: {:?}", slot.view());
    };
    assert_eq!((cells.width(), cells.height()), (28.0, 28.0));
    cells.squares().collect()
}

#[test]
fn a_letter_places_a_square_and_one_without_a_look_a_hole() {
    let workspace = view(
        r##"cells = "a bb", columns = 2, size = 12, gap = 4, radius = 4,
            looks = { a = "accent", b = { color = "#ff0000", scale = 0.5 } }"##,
    );
    let small = Cell {
        look: 1,
        x: 3.0,
        y: 19.0,
        side: 6.0,
        radius: 2.0,
    };
    assert_eq!(squares(&workspace), [
        Cell {
            look: 0,
            x: 0.0,
            y: 0.0,
            side: 12.0,
            radius: 4.0
        },
        small,
        Cell { x: 19.0, ..small },
    ]);
}

#[test]
fn what_cannot_be_drawn_says_why() {
    for (cells, problem) in [
        (r#"cells = "é", columns = 1, looks = {}"#, "ASCII"),
        (r#"cells = "a", columns = 0, looks = {}"#, "from 1 to"),
        (
            r#"cells = "a", columns = 1, looks = { ab = "accent" }"#,
            "one ASCII letter",
        ),
        (
            r#"cells = string.rep("a", 10001), columns = 1, looks = {}"#,
            "at most",
        ),
    ] {
        let workspace = view(cells);
        let error = workspace
            .slot("fleet")
            .unwrap()
            .error()
            .map(ToString::to_string);
        assert!(
            error.as_ref().is_some_and(|error| error.contains(problem)),
            "{cells}: {error:?}"
        );
    }
}
