//! What `ui.luau` costs: the host's update and view with one in it (the
//! source read and hashed on the main thread), what a frame asks of the
//! workspace for it, and, on the worker, mounting one and drawing it again
//! after a click, to compare a change before and after on one machine.

use {
    super::*,
    crate::luau_mount::Shown,
    std::time::{Duration, Instant},
};

/// A component of about `bytes` bytes of source: a counter, padded with a
/// comment.
fn component(bytes: usize) -> String {
    let body = r#"
return mod {
  init = function() return { n = 0 } end,
  update = function(state, msg) state.n += 1 return state end,
  view = function(state)
    local rows = {}
    for i = 1, 40 do rows[i] = ui.row { ui.text { `row {i}` }, ui.badge { tostring(state.n) } } end
    return ui.column { ui.button { "add", msg = "add" }, table.unpack(rows) }
  end,
}
"#;
    format!(
        "{body}--{}\n",
        "x".repeat(bytes.saturating_sub(body.len() + 3))
    )
}

fn host(source: &str, element: bool) -> String {
    let element = if element {
        r#"ui.luau { id = "c", source = SOURCE, trusted = true }"#
    } else {
        r#"ui.text { "placeholder" }"#
    };
    format!(
        "local SOURCE = [==[{source}]==]
return mod {{
  init = function() return {{ n = 0 }} end,
  update = function(state) state.n += 1 end,
  view = function(state) return ui.column {{ ui.text {{ `n {{state.n}}` }}, {element} }} end,
}}"
    )
}

fn median(mut runs: Vec<f64>) -> f64 {
    runs.sort_by(f64::total_cmp);
    runs[runs.len() / 2]
}

/// Microseconds for one update and view of the host.
fn host_update(source: &str, element: bool) -> f64 {
    let dir = app(&[("host", &host(source, element))]);
    let mut workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    const ROUNDS: usize = 200;
    median(
        (0..9)
            .map(|_| {
                let start = Instant::now();
                for _ in 0..ROUNDS {
                    workspace.send("host", "host", Data::from("tick"));
                    std::hint::black_box(workspace.slot("host").unwrap().view());
                }
                start.elapsed().as_secs_f64() * 1e6 / ROUNDS as f64
            })
            .collect(),
    )
}

fn mount_of(workspace: &Workspace) -> crate::LuauMount {
    let Some(Node::Stack(column)) = workspace.slot("host").unwrap().view() else {
        panic!("no column");
    };
    let Node::Luau(mount) = &column.children[1] else {
        panic!("no ui.luau");
    };
    mount.clone()
}

/// Spins until the component's view satisfies `done`; the time it took.
fn until(
    workspace: &mut Workspace,
    mount: &crate::LuauMount,
    done: impl Fn(&Node) -> bool,
) -> Duration {
    let start = Instant::now();
    loop {
        workspace.luau_after_frame();
        workspace.luau_poll();
        if let Shown::Drawn { tree, .. } = workspace.luau("host", mount)
            && done(tree)
        {
            return start.elapsed();
        }
        assert!(start.elapsed() < Duration::from_secs(10), "never drew");
        std::thread::sleep(Duration::from_micros(50));
    }
}

fn badge(tree: &Node) -> Option<&str> {
    let Node::Stack(column) = tree else {
        return None;
    };
    let Node::Stack(row) = column.children.get(1)? else {
        return None;
    };
    match row.children.get(1)? {
        Node::Badge(badge) => Some(&badge.text),
        _ => None,
    }
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core luau_mount_cost -- --ignored --nocapture"]
fn luau_mount_cost() {
    for bytes in [1024, crate::luau_mount::MAX_SOURCE - 64] {
        let source = component(bytes);
        println!(
            "host update+view, {bytes} B source: {:.1} us with ui.luau, {:.1} us with a text instead",
            host_update(&source, true),
            host_update(&source, false),
        );
    }
    let dir = app(&[("host", &host(&component(1024), true))]);
    let mut workspace = Workspace::open(dir.path(), false);
    let mount = mount_of(&workspace);
    // What a frame asks of the workspace for it, once it drew.
    workspace.luau("host", &mount);
    until(&mut workspace, &mount, |tree| badge(tree) == Some("0"));
    const SHOWS: u32 = 100_000;
    let start = Instant::now();
    for _ in 0..SHOWS {
        std::hint::black_box(workspace.luau("host", &mount));
    }
    println!(
        "show per frame: {:.0} ns",
        start.elapsed().as_secs_f64() * 1e9 / f64::from(SHOWS)
    );
    // Mounting: a fresh id each time, from the frame that first shows it to
    // its first view arriving.
    let mounts: Vec<f64> = (0..9)
        .map(|n| {
            let fresh = crate::LuauMount {
                id: format!("m{n}"),
                ..mount.clone()
            };
            workspace.luau("host", &fresh);
            until(&mut workspace, &fresh, |tree| badge(tree) == Some("0")).as_secs_f64() * 1e3
        })
        .collect();
    println!("mount to first view: {:.2} ms (worker)", median(mounts));
    // Redrawing: a click to its next view arriving.
    let key = "host/luau:c";
    let clicks: Vec<f64> = (1..=9)
        .map(|n| {
            let start = Instant::now();
            workspace.dispatch(key, &Action::Send {
                to: None,
                msg: "add".into(),
            });
            let text = n.to_string();
            until(&mut workspace, &mount, |tree| {
                badge(tree) == Some(text.as_str())
            });
            start.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    println!("click to next view: {:.2} ms (worker)", median(clicks));
}
