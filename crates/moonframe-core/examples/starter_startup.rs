//! One fresh-process sample of Starter's shared window loader.
//! See plans/v2-track14-startup.md for the interleaved driver.

use {
    moonframe_core::{SHELL, Workspace, perf::startup},
    serde_json::{Value, json},
    std::{
        env,
        error::Error,
        io::{self, Write as _},
        path::{Path, PathBuf},
        time::Instant,
    },
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn open(root: &Path) -> Workspace {
    Workspace::open_for_window(root, true, None, [("messaging".to_owned(), true)].into())
}

/// Collect evidence after the timed interval. Never invoke a provider,
/// execute a request or open the gallery to manufacture a checked view.
fn evidence(ws: &Workspace) -> Result<Value> {
    let problems = ws.problems();
    if !problems.is_empty() {
        return Err(format!("workspace diagnostics: {problems:?}").into());
    }
    let tree = ws.view_tree(SHELL, &|_| true, &|_, _| None)?;
    if tree.truncated || tree.nodes.is_empty() {
        return Err("missing or truncated shell projection".into());
    }
    let catalogue: Vec<_> = ws
        .components()
        .iter()
        .map(|item| {
            (
                &item.name,
                &item.title,
                format!("{:?}", item.tab),
                format!("{:?}", item.rules),
            )
        })
        .collect();
    let mods: Vec<_> = ws.mod_names().collect();
    let mut imports = Vec::new();
    for name in std::iter::once(SHELL).chain(mods.iter().copied()) {
        let slot = ws.slot(name).ok_or_else(|| format!("missing {name}"))?;
        imports.push((name, slot.loaded_components()?));
    }
    Ok(json!({
        "catalogue": catalogue,
        // Include the actual merged rules. Catalogue entries alone do not
        // establish that their styles reached the running workspace.
        "stylesheet": format!("{:?}", ws.stylesheet()),
        "mods": mods,
        "imports": imports,
        "locale": ws.locale(),
        "views": ws.views_run(),
        "owners": tree.owners,
        "nodes": format!("{:?}", tree.nodes),
        "outbox": ws.outbox_targets().collect::<Vec<_>>(),
    }))
}

fn main() -> Result<()> {
    if cfg!(debug_assertions) {
        return Err("build starter_startup with --release".into());
    }
    let root = PathBuf::from(
        env::args_os()
            .nth(1)
            .ok_or("expected the Starter app path")?,
    );
    startup::mark("starter_open");
    let start = Instant::now();
    let mut ws = open(&root);
    let open_ns = start.elapsed().as_nanos();
    // A one-byte acknowledgement lets the parent measure process launch
    // through open without including verification, reload or teardown.
    let mut output = io::stdout().lock();
    output.write_all(b"!")?;
    output.flush()?;
    let cold = evidence(&ws)?;
    let start = Instant::now();
    ws.reload();
    let reload_ns = start.elapsed().as_nanos();
    let warm = evidence(&ws)?;
    serde_json::to_writer(
        &mut output,
        &json!({
            "open_ns": open_ns,
            "reload_ns": reload_ns,
            "cold": cold,
            "warm": warm,
        }),
    )?;
    output.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use {super::*, std::fs};

    #[test]
    fn starter_loads_without_gallery_and_reloads() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
        let mut ws = open(&root);
        let cold = evidence(&ws)?;
        assert!(ws.mod_names().any(|name| name == "explorer"));
        assert!(ws.components().iter().any(|item| item.name == "tabbed"));
        assert!(
            ws.components()
                .iter()
                .all(|item| ws.demo(&item.name).is_none())
        );
        ws.reload();
        let warm = evidence(&ws)?;
        assert_eq!(cold["catalogue"], warm["catalogue"]);
        assert_eq!(cold["mods"], warm["mods"]);
        assert!(
            ws.components()
                .iter()
                .all(|item| ws.demo(&item.name).is_none())
        );
        Ok(())
    }

    #[test]
    fn evidence_includes_component_rules_merged_into_the_stylesheet() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("main.luau"),
            "return mod { view = function() return ui.text 'ok' end }",
        )?;
        let components = dir.path().join("components");
        fs::create_dir(&components)?;
        let before = evidence(&open(dir.path()))?;
        fs::write(
            components.join("chip.luau"),
            r#"return component {
            title = "Chip", when = "A label", props = {}, example = {},
            styles = { [".chip"] = { padding = 6 } },
            build = function() return ui.row { class = "chip" } end,
        }"#,
        )?;
        let after = evidence(&open(dir.path()))?;
        assert_eq!(before["nodes"], after["nodes"]);
        assert_ne!(before["stylesheet"], after["stylesheet"]);
        Ok(())
    }

    #[test]
    fn evidence_rejects_diagnostics_and_sees_same_length_edits() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("main.luau");
        let source = "return mod { view = function() return ui.text 'first' end }";
        fs::write(&file, source)?;
        let mut ws = open(dir.path());
        let before = evidence(&ws)?;
        fs::write(&file, source.replace("first", "other"))?;
        ws.reload();
        let after = evidence(&ws)?;
        assert_ne!(before["nodes"], after["nodes"]);
        fs::write(&file, "return mod {")?;
        ws.reload();
        assert!(evidence(&ws).is_err());
        assert!(evidence(&open(dir.path())).is_err());
        fs::write(&file, source)?;
        ws.reload();
        assert_eq!(before["nodes"], evidence(&ws)?["nodes"]);
        Ok(())
    }
}
