//! Times what turning a plugin on or off holds the main thread for, with a
//! plugin of a mod, components and a provider over the starter app:
//!
//!   cargo bench --locked -p moonframe-providers --no-default-features \
//!     --bench plugin_change_bench
//!
//! `on the main thread` reads and loads there, as the Plugins window did
//! before its files were read ahead. `read ahead` is what a worker does
//! now, and `then applied` what is left for the main thread. The files are
//! in the system's cache: a disk that has to be waited for costs more.

use {
    moonframe_core::{Roots, Workspace},
    moonframe_providers::{Natives, ProviderOptions, Providers},
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        path::{Path, PathBuf},
        sync::Arc,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const CHANGES: usize = 200;
const WARMUP: usize = 10;

fn write(root: &Path, file: &str, text: &str) -> BenchResult {
    let path = root.join(file);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    Ok(fs::write(path, text)?)
}

fn plugin(root: &Path) -> BenchResult {
    for index in 0..10 {
        write(
            root,
            &format!("components/plugin-part-{index}.luau"),
            "return component { build = function() return ui.text 'part' end }",
        )?;
    }
    write(
        root,
        "mods/plugin-panel/main.luau",
        r#"return mod { region = "right", view = function() return use "plugin-part-3" {} end }"#,
    )?;
    write(
        root,
        "providers/plugin-data/provider.toml",
        "kind = 'static'\nfile = 'data.json'",
    )?;
    write(root, "providers/plugin-data/data.json", "{}")
}

fn report(label: &str, samples: &mut [Duration]) {
    samples.sort_unstable();
    let at = |q: f64| samples[((samples.len() as f64 * q) as usize).min(samples.len() - 1)];
    println!(
        "{label} (n={}): p50={:.2?}  p95={:.2?}  max={:.2?}",
        samples.len(),
        at(0.5),
        at(0.95),
        at(1.0),
    );
}

/// Turns the plugin on and off, with `change` timing its own parts.
fn run<const N: usize>(
    labels: [&str; N],
    layers: &[Roots; 2],
    change: impl Fn(&mut Workspace, &mut Providers, Roots) -> [Duration; N],
) -> BenchResult {
    let build = tempfile::tempdir()?;
    let mut workspace = Workspace::open_for_window(layers[0].clone(), false, None, BTreeMap::new());
    // None is started: only finding them is timed.
    let mut providers = Providers::start_configured(
        layers[0].clone(),
        build.path(),
        Arc::new(|_| {}),
        Natives::new(),
        Some(BTreeSet::new()),
        ProviderOptions::default(),
    );
    let mut samples = [(); N].map(|()| Vec::with_capacity(CHANGES));
    for index in 0..WARMUP + CHANGES {
        let on = index % 2 == 0;
        let took = change(
            &mut workspace,
            &mut providers,
            layers[usize::from(on)].clone(),
        );
        if workspace.slot("plugin-panel").is_some() != on
            || providers.discovered().any(|name| name == "plugin-data") != on
        {
            return Err("the change was not applied".into());
        }
        if index >= WARMUP {
            for (samples, took) in samples.iter_mut().zip(took) {
                samples.push(took);
            }
        }
    }
    for (label, samples) in labels.iter().zip(&mut samples) {
        report(label, samples);
    }
    Ok(())
}

fn main() -> BenchResult {
    let app = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let folder = tempfile::tempdir()?;
    plugin(folder.path())?;
    let layers = [
        Roots::new([app.clone()]),
        Roots::new([app, folder.path().to_owned()]),
    ];
    run(
        ["on the main thread"],
        &layers,
        |workspace, providers, roots| {
            let started = Instant::now();
            workspace.set_roots(roots.clone());
            providers.set_roots(roots);
            [started.elapsed()]
        },
    )?;
    run(
        ["read ahead", "then applied"],
        &layers,
        |workspace, providers, roots| {
            let (read, find) = (workspace.reader(), providers.finder());
            let started = Instant::now();
            let (files, found) = (read(roots.clone()), find(roots));
            let ahead = started.elapsed();
            let started = Instant::now();
            workspace.set_roots_read(files);
            providers.set_discovery(found);
            [ahead, started.elapsed()]
        },
    )
}
