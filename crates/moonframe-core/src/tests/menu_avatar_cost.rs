//! What a picture on each menu row costs a redraw: a recipient field's
//! twenty suggestions with person icons against the same twenty with faces
//! (`src`, drawn as an `avatar` with an image), rounds interleaved so a busy
//! machine weighs on both alike. A timing, run by hand.

use {
    super::*,
    crate::{AppLayer, Roots},
    std::time::Instant,
};

// A mod drawing twenty suggestions, with a face each when `faces` is set; the
// names read `app.n` so every host change redraws them.
fn open(faces: bool) -> (tempfile::TempDir, Workspace) {
    let face = if faces {
        "src = `faces/p{i}.jpg`,"
    } else {
        ""
    };
    let source = format!(
        r#"
local recipient_field = use "recipient-field"

return mod {{
  view = function(_, app)
    local suggestions = {{}}
    for i = 1, 20 do
      table.insert(suggestions, {{ name = `Person {{i}} {{app.n}}`, email = `p{{i}}@acme.example`, {face} }})
    end
    return recipient_field {{ label = "To", value = "p", suggestions = suggestions, highlighted = 1 }}
  end,
}}
"#
    );
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", &source);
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
    (dir, workspace)
}

// Microseconds per redraw over 200 host changes.
fn round(workspace: &mut Workspace, base: i64) -> f64 {
    let start = Instant::now();
    for i in 0..200 {
        workspace.set_host("n", Data::Integer(base + i));
    }
    start.elapsed().as_secs_f64() * 1e6 / 200.0
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core menu_avatar_cost -- --ignored --nocapture"]
fn menu_rows_with_faces() {
    let (_icons_dir, mut icons) = open(false);
    let (_faces_dir, mut faces) = open(true);
    round(&mut icons, 0);
    round(&mut faces, 0);
    let (mut with_icons, mut with_faces) = (Vec::new(), Vec::new());
    for r in 1..=40 {
        with_icons.push(round(&mut icons, 1000 * r));
        with_faces.push(round(&mut faces, 1000 * r));
    }
    for times in [&mut with_icons, &mut with_faces] {
        times.sort_by(f64::total_cmp);
    }
    eprintln!(
        "20-row menu redraw, µs: icons min {:.0} median {:.0}; faces min {:.0} median {:.0}",
        with_icons[0], with_icons[20], with_faces[0], with_faces[20]
    );
}
