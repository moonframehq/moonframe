//! First uses in a fresh window, with no agent or providers running.
//! Run with cargo test --release -p moonframe-core --lib simple_window_cost -- --ignored --nocapture
use {
    super::*,
    crate::{ReadAhead, vm},
    std::time::Instant,
};

#[test]
#[ignore = "release timings"]
fn simple_window_cost() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let starter = fs::read_to_string(root.join("apps/simple/templates/tasks.luau")).unwrap();
    let mut samples = std::collections::BTreeMap::new();
    for round in 0..17 {
        let user = tempfile::tempdir().unwrap();
        write(user.path(), "mods/window-1/main.luau", &starter);
        let roots = profile(&root, user.path()).loading_on_mount(["window-*".into()]);
        vm::clear_compiled_cache();
        let mut measure = |label, start: Instant| {
            let elapsed = start.elapsed();
            if round >= 2 {
                samples.entry(label).or_insert_with(Vec::new).push(elapsed);
            }
        };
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
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
    for (label, mut times) in samples {
        times.sort_unstable();
        eprintln!(
            "{label}: median {:?}, p95 {:?}",
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
    }
}
