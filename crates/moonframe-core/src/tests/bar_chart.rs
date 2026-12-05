//! `bar-chart`: a bucket with `msg` sends it when its column is clicked.

use {
    super::*,
    crate::{Action, AppLayer, Roots},
};

fn with_builtin_components(source: &str) -> Workspace {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", source);
    let builtin = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let roots = Roots::bundled(builtin, vec![], AppLayer {
        path: dir.path().to_path_buf(),
        keep: vec![],
    });
    let workspace = Workspace::open(roots, false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    workspace
}

/// The actions of the columns that send something, in order.
fn picks(node: &Node, out: &mut Vec<Action>) {
    if let Node::Stack(stack) = node {
        if stack
            .look
            .class
            .iter()
            .any(|class| class == "bar-chart-pick")
            && let Some(action) = &stack.action
        {
            out.push(action.clone());
        }
        for child in &stack.children {
            picks(child, out);
        }
    }
}

#[test]
fn a_bucket_with_msg_sends_it_when_clicked() {
    let workspace = with_builtin_components(
        r#"
local bar_chart = use "bar-chart"

return mod {
  view = function()
    return bar_chart {
      to = "analytics",
      buckets = {
        { label = "Mon", values = { 4 }, msg = { day = "2026-11-30" } },
        { label = "Tue", values = { 6 } },
        { label = "Wed", values = { 2 }, msg = "wednesday" },
      },
    }
  end,
}
"#,
    );
    let tree = workspace.slot(SHELL).unwrap().view().unwrap();
    let mut found = Vec::new();
    picks(tree, &mut found);
    let day = Data::Map(
        [("day".to_owned(), Data::from("2026-11-30"))]
            .into_iter()
            .collect(),
    );
    // Tuesday's column has no msg: it is no pick, and sends nothing.
    assert_eq!(found, [
        Action::Send {
            to: Some("analytics".to_owned()),
            msg: day,
        },
        Action::Send {
            to: Some("analytics".to_owned()),
            msg: Data::from("wednesday"),
        },
    ]);
}
