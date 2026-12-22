//! What switching between tabs costs the workspace, each tab a mounted
//! instance as a tabbed app has: a timing, run by hand.

use {super::*, std::time::Instant};

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core instance_cost -- --ignored --nocapture"]
fn switching_tabs_of_instances() {
    let bench = r#"
return mod {
  view = function(_, app)
    local tab = app.tab or 1
    local strip = {}
    for i = 1, 10 do
      table.insert(strip, ui.button { `{i}`, msg = { pick = i } })
    end
    return ui.column {
      ui.row(strip),
      ui.mount { "pane", id = `t{tab}`, props = { tab = tab } },
    }
  end,
}"#;
    let pane = r#"
return mod {
  init = function(previous) return previous or { opened = 0 } end,
  view = function(state, _, props)
    return ui.column { ui.text(`tab {props and props.tab or 0}`) }
  end,
}"#;
    let dir = app(&[("bench", bench), ("pane", pane)]);
    let mut workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    let mut times = Vec::new();
    let rounds: usize = std::env::var("ROUNDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(20);
    for round in 0..rounds {
        for tab in 1..=10_i64 {
            let started = Instant::now();
            workspace.set_host("tab", Data::Integer(tab));
            if round > 0 {
                times.push(started.elapsed());
            }
        }
    }
    times.sort();
    let at = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    println!(
        "switch: p50 {:?}, p99 {:?}, max {:?}",
        at(0.5),
        at(0.99),
        at(1.0)
    );
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core opening_the_starter -- --ignored --nocapture"]
fn opening_the_starter_app() {
    let starter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let fastest = |open: &dyn Fn() -> Workspace| {
        (0..5)
            .map(|_| {
                let started = Instant::now();
                drop(open());
                started.elapsed()
            })
            .min()
            .unwrap_or_default()
    };
    let headless = fastest(&|| Workspace::open(starter.as_path(), false));
    let window =
        fastest(&|| Workspace::open_for_window(starter.as_path(), false, None, Default::default()));
    println!("open, fastest of 5: with demos {headless:?}, for a window {window:?}");
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core bytecode_cache_cliff -- --ignored --nocapture"]
fn bytecode_cache_cliff() {
    // 600 distinct Luau modules (just past the old 512 hard-clear limit) loaded
    // repeatedly across VMs, as a large app with many mods/components does.
    let sources: Vec<String> = (0..600)
        .map(|i| {
            format!(
                "return function(x)\n  local sum = {i}\n  for j = 1, 8 do sum += x + j end\n  return sum\nend"
            )
        })
        .collect();
    let lua = mlua::Lua::new();
    // Warm up one full pass.
    for (i, src) in sources.iter().enumerate() {
        let _: mlua::Function = crate::vm::text(&lua, src, &format!("m{i}")).eval().unwrap();
    }
    let mut rounds = Vec::new();
    for _ in 0..10 {
        let started = Instant::now();
        for (i, src) in sources.iter().enumerate() {
            let _: mlua::Function = crate::vm::text(&lua, src, &format!("m{i}")).eval().unwrap();
        }
        rounds.push(started.elapsed());
    }
    rounds.sort();
    let median = rounds[rounds.len() / 2];
    println!(
        "600-source pass (median of 10): {median:?}, min {:?}, max {:?}",
        rounds[0],
        rounds[rounds.len() - 1]
    );
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core startup_breakdown -- --ignored --nocapture"]
fn startup_breakdown() {
    let starter = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let roots = crate::Roots::from(starter.as_path());

    // 1. Collect all Luau files in app/ (style, shell, mods, components, demos).
    let mut component_files = Vec::new();
    let mut demo_files = Vec::new();
    let mut other_files = Vec::new();
    if let Some(p) = roots.file("style.luau") {
        other_files.push(p);
    }
    if let Some(p) = roots.file("main.luau") {
        other_files.push(p);
    }
    for folder in roots.folders("mods", "main.luau").into_values() {
        other_files.push(folder.join("main.luau"));
    }
    for path in roots.entries("components", "luau").into_values() {
        component_files.push(path);
    }
    for path in roots.entries("components/demos", "luau").into_values() {
        demo_files.push(path);
    }

    let read_all = |paths: &[PathBuf]| -> Vec<String> {
        paths
            .iter()
            .filter_map(|p| fs::read_to_string(p).ok())
            .collect()
    };

    let t_read = Instant::now();
    let comp_sources = read_all(&component_files);
    let demo_sources = read_all(&demo_files);
    let other_sources = read_all(&other_files);
    let read_dur = t_read.elapsed();

    let comp_bytes: usize = comp_sources.iter().map(String::len).sum();
    let demo_bytes: usize = demo_sources.iter().map(String::len).sum();
    let other_bytes: usize = other_sources.iter().map(String::len).sum();

    let compile_set = |sources: &[String]| -> (std::time::Duration, usize) {
        let t = Instant::now();
        let bytes: usize = sources
            .iter()
            .filter_map(|s| crate::vm::compile_only(s))
            .sum();
        (t.elapsed(), bytes)
    };

    let (t_comp_compile, comp_bc) = compile_set(&comp_sources);
    let (t_demo_compile, demo_bc) = compile_set(&demo_sources);
    let (t_other_compile, other_bc) = compile_set(&other_sources);

    // 2. Measure Library::catalogue alone (cold vs warm).
    let library = crate::component::Library::read(roots.entries("components", "luau"));
    let sheet = crate::Stylesheet::default();
    crate::vm::clear_compiled_cache();
    let t = Instant::now();
    let catalogue = library.catalogue(&sheet);
    let catalogue_cold = t.elapsed();
    let (cat_entries, cat_bytes) = crate::vm::compiled_cache_stats();

    let t = Instant::now();
    let _ = library.catalogue(&sheet);
    let catalogue_warm = t.elapsed();

    // 3. Measure opening empty VMs (same count as components, with warm prelude).
    let meter = crate::vm::Meter::default();
    let t = Instant::now();
    for i in 0..catalogue.len() {
        let _lua = crate::vm::open(
            &format!("bench/{i}"),
            &meter,
            &library,
            crate::vm::SMALL_MEMORY,
        )
        .unwrap();
    }
    let vm_open_only = t.elapsed();

    // 4. Measure full Workspace::open_for_window (cold vs warm, best of 3 warm).
    crate::vm::clear_compiled_cache();
    let t = Instant::now();
    let ws = Workspace::open_for_window(starter.as_path(), false, None, Default::default());
    let window_cold = t.elapsed();
    let (win_entries, win_bytes) = crate::vm::compiled_cache_stats();
    drop(ws);

    let window_warm = (0..3)
        .map(|_| {
            let t = Instant::now();
            let ws = Workspace::open_for_window(starter.as_path(), false, None, Default::default());
            let d = t.elapsed();
            drop(ws);
            d
        })
        .min()
        .unwrap_or_default();

    // 5. Measure full Workspace::open with demos (cold vs warm, best of 3 warm).
    crate::vm::clear_compiled_cache();
    let t = Instant::now();
    let ws = Workspace::open(starter.as_path(), false);
    let demos_cold = t.elapsed();
    let (demo_entries, demo_cache_bytes) = crate::vm::compiled_cache_stats();
    drop(ws);

    let demos_warm = (0..3)
        .map(|_| {
            let t = Instant::now();
            let ws = Workspace::open(starter.as_path(), false);
            let d = t.elapsed();
            drop(ws);
            d
        })
        .min()
        .unwrap_or_default();

    println!("=== Starter app/ inventory ===");
    println!(
        "components: {} ({:.1} KiB src -> {:.1} KiB bc)",
        comp_sources.len(),
        comp_bytes as f64 / 1024.0,
        comp_bc as f64 / 1024.0
    );
    println!(
        "demos:      {} ({:.1} KiB src -> {:.1} KiB bc)",
        demo_sources.len(),
        demo_bytes as f64 / 1024.0,
        demo_bc as f64 / 1024.0
    );
    println!(
        "shell+mods: {} ({:.1} KiB src -> {:.1} KiB bc)",
        other_sources.len(),
        other_bytes as f64 / 1024.0,
        other_bc as f64 / 1024.0
    );
    println!();
    println!("=== Pure Luau compile & disk read ===");
    println!("disk read (all files): {read_dur:?}");
    println!(
        "compile components:    {t_comp_compile:?}\ncompile demos:         {t_demo_compile:?}\ncompile shell+mods:    {t_other_compile:?}\ncompile total:         {:?}",
        t_comp_compile + t_demo_compile + t_other_compile
    );
    println!();
    println!("=== VM & catalogue breakdown ===");
    println!(
        "vm::open x{} (warm prelude): {vm_open_only:?}",
        catalogue.len()
    );
    println!(
        "library.catalogue cold: {catalogue_cold:?} ({cat_entries} cached, {:.1} KiB)",
        cat_bytes as f64 / 1024.0
    );
    println!("library.catalogue warm: {catalogue_warm:?}");
    println!();
    println!("=== Full Workspace open ===");
    println!(
        "open_for_window cold: {window_cold:?} ({win_entries} cached, {:.1} KiB)",
        win_bytes as f64 / 1024.0
    );
    println!("open_for_window warm: {window_warm:?} (best of 3)");
    println!(
        "open (with demos) cold: {demos_cold:?} ({demo_entries} cached, {:.1} KiB)",
        demo_cache_bytes as f64 / 1024.0
    );
    println!("open (with demos) warm: {demos_warm:?} (best of 3)");
}
