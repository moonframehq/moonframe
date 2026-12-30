//! Probe a generated window without starting providers or dispatching host
//! commands. Reopen a real store after each candidate action. A clean
//! restart and an otherwise untouched UI are the persistence controls.
#[path = "../../../moonframe-core/tests/support/simple_manifest.rs"]
mod simple_manifest;

use {
    crate::Store,
    moonframe_core::{Acting, AppLayer, Input, Roots, ViewAct, ViewTree, Workspace},
    serde_json::{Value, json},
    std::{env, fs, path::Path, time::Instant},
};

const WINDOW: &str = "window-1#shown";
const MARK: &str = "Juniper 4827";

fn open(root: &Path, dir: &Path) -> Workspace {
    let roots = Roots::profile(
        root.join("app"),
        simple_manifest::packages(root, None).unwrap(),
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: vec![],
        }),
        None,
        dir.join("profile"),
    );
    let db = Store::open(&dir.join("state.db")).unwrap();
    Workspace::open_for_window(roots, false, Some(Box::new(db)), Default::default())
}

fn read(ws: &Workspace) -> Result<ViewTree, String> {
    if !ws.problems().is_empty() {
        return Err(format!("{:?}", ws.problems()));
    }
    let tree = ws.view_tree(WINDOW, &|_| true, &|_, _| None)?;
    for owner in &tree.owners {
        if let Some(slot) = ws.slot(owner) {
            if let Some(e) = slot.broken().first() {
                return Err(format!("{owner}: {e}"));
            }
            if let Some(Err(e)) = slot.state() {
                return Err(format!("{owner}: {e}"));
            }
        }
    }
    if tree.nodes.is_empty() {
        return Err("no accessible nodes".into());
    }
    Ok(tree)
}

// References can change after a reload. Compare what the user sees.
fn visible(tree: &ViewTree) -> String {
    tree.nodes
        .iter()
        .map(|node| {
            format!(
                "{} {} {:?} {} {}",
                node.role, node.name, node.value, node.selected, node.disabled
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn commands(ws: &mut Workspace) -> Vec<String> {
    let mut seen: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .filter_map(|(to, from, _)| from.starts_with("window-1").then_some(to))
        .collect();
    for (from, _) in ws.take_requests() {
        if from.starts_with("window-1") {
            seen.push("host request".to_owned());
        }
    }
    seen
}

fn profile(source: &str) -> tempfile::TempDir {
    let scratch = tempfile::tempdir().unwrap();
    let folder = scratch.path();
    let window = folder.join("profile/mods/window-1");
    fs::create_dir_all(&window).unwrap();
    fs::write(window.join("main.luau"), source).unwrap();
    fs::write(
        folder.join("profile/main.luau"),
        r#"return mod { view = function()
        return ui.mount { "window-1", id = "shown", props = { shown = true } }
    end }"#,
    )
    .unwrap();
    scratch
}

fn probe(source: &str, root: &Path, dir: &Path) -> Result<Value, String> {
    let scratch = profile(source);
    let folder = scratch.path();
    let began = Instant::now();
    let mut ws = open(root, folder);
    let first = read(&ws)?;
    let elapsed = began.elapsed().as_secs_f64() * 1000.;
    let baseline = visible(&first);
    fs::write(dir.join("initial.txt"), first.lines()).unwrap();
    let initial = commands(&mut ws);
    ws.flush();
    drop(ws);
    let ws = open(root, folder);
    let stable = visible(&read(&ws)?) == baseline;
    drop(ws);
    let mut actions = vec![];
    let mut best = 0;
    let mut candidates = first
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| !n.disabled && (n.local_message || n.role == "textbox"))
        .collect::<Vec<_>>();
    candidates.sort_by_key(|(_, n)| {
        if n.role == "textbox" {
            0
        } else if n.selected {
            2
        } else {
            1
        }
    });
    for (i, control) in candidates.iter().take(12) {
        let trial = profile(source);
        let folder = trial.path();
        let mut ws = open(root, folder);
        let tree = read(&ws)?;
        let Some(node) = tree.nodes.get(*i) else {
            continue;
        };
        if node.name != control.name || node.role != control.role {
            continue;
        }
        let how = if node.role == "textbox" {
            ViewAct::Fill(MARK.to_owned())
        } else {
            ViewAct::Click
        };
        let Ok(act) = ws.view_act(WINDOW, &|_| true, &node.reference, &how) else {
            continue;
        };
        commands(&mut ws);
        match act {
            Acting::Send { owner, action } => {
                ws.dispatch_press(&owner, &action);
            },
            Acting::Fill {
                owner,
                change: Some(change),
                text,
                ..
            } => ws.send(&owner, &owner, Input::message(&change, &text)),
            _ => continue,
        }
        let sent = commands(&mut ws);
        let after = match read(&ws) {
            Ok(v) => v,
            Err(error) => {
                actions.push(json!({"name":node.name,"error":error}));
                continue;
            },
        };
        let updated = visible(&after);
        let changed = updated != visible(&tree);
        ws.flush();
        drop(ws);
        let again = open(root, folder);
        let restored = match read(&again) {
            Ok(v) => v,
            Err(error) => {
                actions.push(json!({"name":node.name, "changed":changed, "reopen_error":error}));
                best = best.max(usize::from(changed));
                continue;
            },
        };
        let saved = stable && changed && updated == visible(&restored) && updated != baseline;
        let rank = if saved {
            2
        } else {
            usize::from(changed)
        };
        if rank > best {
            fs::write(dir.join("changed.txt"), after.lines()).unwrap();
            fs::write(dir.join("reopened.txt"), restored.lines()).unwrap();
            best = rank;
        }
        actions.push(
            json!({"name":node.name,"role":node.role,"changed":changed,"saved":saved,"sent":sent}),
        );
        if saved {
            break;
        }
    }
    Ok(json!({
        "nodes": first.nodes.len(), "controls": candidates.len(), "ui": true,
        "ms": elapsed, "stable": stable, "outbound": initial, "actions": actions,
        "changed": best > 0, "saved": best == 2,
    }))
}

#[test]
#[ignore = "a generated Simple window, supplied by the prompt benchmark"]
fn evaluate_generated_window() {
    let dir = env::var("SIMPLE_CASE").unwrap();
    let dir = Path::new(&dir);
    let source = fs::read_to_string(dir.join("user/mods/window-1/main.luau")).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result =
        probe(&source, &root, dir).unwrap_or_else(|error| json!({"ui":false,"error":error}));
    fs::write(dir.join("evaluation.json"), result.to_string()).unwrap();
}
