//! First uses in a fresh window, with no agent or providers running.
//! Run with cargo test --release -p moonframe-core --lib simple_window_cost -- --ignored --nocapture
//! With SIMPLE_BEFORE=/path/to/baseline, that tree's Luau is timed too, in turns, with this one build.
use {
    super::*,
    crate::{ReadAhead, vm},
    std::{
        collections::BTreeMap,
        path::PathBuf,
        time::{Duration, Instant},
    },
};

#[test]
#[ignore = "release timings"]
fn simple_window_cost() {
    let mut roots = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")];
    if let Some(before) = std::env::var_os("SIMPLE_BEFORE") {
        roots.insert(0, before.into());
    }
    for (root, samples) in roots.iter().zip(samples(&roots)) {
        eprintln!("{}", root.display());
        for (label, mut times) in samples {
            times.sort_unstable();
            eprintln!(
                "{label}: median {:?}, p95 {:?}",
                times[times.len() / 2],
                times[times.len() * 95 / 100]
            );
        }
    }
}

fn samples(roots: &[PathBuf]) -> Vec<BTreeMap<&'static str, Vec<Duration>>> {
    let mut samples = vec![BTreeMap::new(); roots.len()];
    for round in 0..17 {
        for (root, samples) in roots.iter().zip(&mut samples) {
            first_uses(root, &mut |label, start| {
                let elapsed = start.elapsed();
                if round >= 2 {
                    samples.entry(label).or_insert_with(Vec::new).push(elapsed);
                }
            });
        }
    }
    samples
}

fn benchmark_profile(root: &Path, user: &Path) -> Roots {
    let manifest = fs::read_to_string(root.join("apps/simple/moonframe.toml")).unwrap();
    let deferred = simple_manifest::string_list(&manifest, "app", "on_mount").unwrap();
    profile(root, user).loading_on_mount(deferred)
}

#[test]
fn benchmark_leaves_deferred_panes_unloaded_at_idle() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let user = tempfile::tempdir().unwrap();
    let roots = benchmark_profile(&root, user.path());
    let panes = ["devtools-activity", "git-workspace"];
    for pane in panes {
        assert!(roots.loads_on_mount(pane), "{pane}");
    }
    let mut ws = Workspace::open_for_window(roots, false, None, Default::default());
    connect(&mut ws);
    for pane in panes {
        assert!(ws.mod_names().any(|name| name == pane), "{pane}");
        assert!(
            ws.slot(pane).is_none_or(|slot| slot.view().is_none()),
            "{pane}"
        );
    }
}

fn first_uses(root: &Path, measure: &mut impl FnMut(&'static str, Instant)) {
    let starter = fs::read_to_string(root.join("apps/simple/templates/tasks.luau")).unwrap();
    let user = tempfile::tempdir().unwrap();
    write(user.path(), "mods/window-1/main.luau", &starter);
    write_activity(user.path());
    let roots = benchmark_profile(root, user.path());
    vm::clear_compiled_cache();
    let start = Instant::now();
    let ahead = std::thread::spawn(move || ReadAhead::for_window(roots, Default::default()))
        .join()
        .unwrap();
    measure("read ahead", start);
    let start = Instant::now();
    let mut ws = Workspace::open_for_window_read(
        ahead,
        false,
        Some(Box::<Memory>::default()),
        Default::default(),
    );
    measure("load workspace", start);
    connect(&mut ws);

    let start = Instant::now();
    let brief = send(&mut ws, "Build a Kanban task board");
    measure("first send", start);
    assert!(brief.contains("tasks.luau"));
    let start = Instant::now();
    ws.send(SHELL, SHELL, "examples".into());
    measure("examples", start);
    let start = Instant::now();
    press(&mut ws, HISTORY, "App ideas");
    measure("app ideas", start);
    let start = Instant::now();
    ws.send(
        IDEAS,
        IDEAS,
        Data::map([("msg", "query".into()), ("value", "kanban".into())]),
    );
    measure("search", start);
    assert!(
        ws.view_tree(IDEAS, &|_| true, &|_, _| None)
            .unwrap()
            .lines()
            .contains("Use Project board prompt")
    );

    let start = Instant::now();
    let window = ws.prepare_mod_window("window-1").unwrap();
    measure("open starter", start);
    assert!(window.view().is_some());

    show_activity(&mut ws);
    for label in ["open app chat", "open app chat again"] {
        let start = Instant::now();
        open_panel(&mut ws);
        measure(label, start);
        assert!(ws.slot(PANEL_TALK).is_some());
        ws.send(SHELL, PANEL, "close".into());
        assert!(ws.slot(PANEL_TALK).is_none());
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// Run alone in a new process for each sample. Idle allocator pages from
/// catalogue workers count here even after their Luau states have gone.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "process memory, run simple_window_memory alone with --ignored --nocapture"]
fn simple_window_memory() {
    fn sample(stage: &str) {
        let rollup = fs::read_to_string("/proc/self/smaps_rollup").unwrap();
        let anon = rollup
            .lines()
            .find(|line| line.starts_with("Pss_Anon:"))
            .unwrap();
        eprintln!("{stage} {anon}");
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let user = tempfile::tempdir().unwrap();
    let roots = benchmark_profile(&root, user.path());
    sample("start");
    let ahead = std::thread::spawn(move || ReadAhead::for_window(roots, Default::default()))
        .join()
        .unwrap();
    sample("read ahead");
    let mut ws = Workspace::open_for_window_read(
        ahead,
        false,
        Some(Box::<Memory>::default()),
        Default::default(),
    );
    connect(&mut ws);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    sample("idle");
    let (entries, bytes) = vm::compiled_cache_stats();
    eprintln!("compiled cache {entries} entries, {bytes} bytes");
    assert!(send(&mut ws, "Build a Kanban task board").contains("tasks.luau"));
}
