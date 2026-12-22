//! Synthetic host fixtures. The review shell has its own VM and receives
//! only declarative [ReviewSummary] data. It cannot dispatch to the live provider.
use {
    moonframe_core::{CaptureGrant, Data, Workspace},
    moonframe_providers::window_agent::review::{ReviewCopy, ReviewSummary},
    std::{fs, path::Path},
    tempfile::TempDir,
};

pub const MOUNTS: &[(&str, u32)] = &[
    ("sidebar", 260),
    ("sidebar#edge", 280),
    ("sidebar#wide", 320),
];

pub fn mount(root: &Path) {
    let mut panes = String::new();
    for &(owner, width) in MOUNTS {
        let mount = match owner.split_once('#') {
            None => format!("ui.mount \"{owner}\""),
            Some((name, id)) => format!("ui.mount {{\"{name}\", id=\"{id}\"}}"),
        };
        panes.push_str(&format!(
            "ui.column {{ class='pane', width={width}, shrink=false, {mount} }},\n"
        ));
    }
    let shell = format!(
        "return mod {{ view=function() return ui.row {{ grow=true, gap='none', {panes} }} end }}"
    );
    fs::write(root.join("main.luau"), shell).unwrap();
}

pub fn relay_copy() -> ReviewCopy {
    ReviewCopy::new(
        "inline time",
        "Checked sidebars",
        "Time inline",
        "Time below the name",
    )
}

pub fn dialog() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let components = dir.path().join("components");
    fs::create_dir(&components).unwrap();
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/components");
    for file in ["confirm.luau", "dialog.luau"] {
        fs::copy(app.join(file), components.join(file)).unwrap();
    }
    fs::write(
        dir.path().join("main.luau"),
        ReviewSummary::review_shell_luau(),
    )
    .unwrap();
    dir
}

pub fn decision(ws: &Workspace) -> bool {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(!ws.has_outgoing());
    ReviewSummary::decision(ws).expect("missing review decision")
}

// Restore the original geometry so only the peer revision reveals the race.
pub fn remeasure_peer(ws: &mut Workspace, picked: CaptureGrant<'_>) {
    let peer = "sidebar#wide";
    let grant = CaptureGrant {
        owner: peer,
        ..picked
    };
    let prior = ws.component_revision(peer, grant).unwrap();
    for width in [310_i64, 320] {
        ws.send(
            peer,
            peer,
            Data::map([("pane", true.into()), ("width", width.into())]),
        );
    }
    assert_ne!(ws.component_revision(peer, grant).unwrap(), prior);
}

// Each measured width must be visible beside its own candidate result.
// Width labels alone would miss a clipped or swapped detail column.
pub fn verify_summary(review: &Data, centers: impl Fn(&str) -> Vec<f32>) {
    let Some(Data::List(items)) = review.get("items") else {
        panic!("missing review items")
    };
    for key in ["title", "message"] {
        let text = review.get(key).and_then(Data::as_str).unwrap();
        assert_eq!(centers(text).len(), 1, "missing {key}");
    }
    for item in items {
        let label = item.get("label").and_then(Data::as_str).unwrap();
        let detail = item.get("detail").and_then(Data::as_str).unwrap();
        let ys = centers(label);
        assert_eq!(ys.len(), 1, "missing {label}");
        assert!(
            centers(detail).iter().any(|y| (y - ys[0]).abs() < 3.),
            "{label} missing {detail}"
        );
        eprintln!("transfer_dialog,{label},{detail}");
    }
}
