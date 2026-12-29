//! Time opening a received month calendar from history, including the shell
//! update and Luau view construction, excluding disk, provider and GPU work.
//! Set MOONFRAME_SIMPLE_BASE to a checkout with app, apps/simple and
//! examples/projects to run both sets of views in the same release binary.

use {super::*, crate::entries::Entries, std::time::Instant};

#[test]
#[ignore = "cargo test --release -p moonframe-core received_ui_cost -- --ignored --nocapture"]
fn received_ui_cost() {
    let user = folder();
    let copy = tempfile::tempdir().unwrap();
    write(copy.path(), "window/main.luau", MONTH);
    let entries = Entries::default();
    entries
        .add_received("month", copy.path().join("window"))
        .unwrap();
    let item = map([
        ("id", "month".into()),
        ("title", "Month".into()),
        ("window", true.into()),
        ("messages", Data::List(vec![])),
    ]);
    let service = map([("copies", Data::List(vec![item]))]);
    let measure = |label: &str, root: &Path| {
        let mut ws = Workspace::open(entries.apply(roots_at(user.path(), root)), false);
        simple_plugins::sized(&mut ws, 1200, 760);
        ws.set_host("chat", service.clone());
        let mut samples = Vec::new();
        for run in 0..110 {
            ws.send(SHELL, SHELL, "history".into());
            settle(&mut ws);
            assert!(ws.slot("received:month#shown").is_none());
            let open = map([("copy", "month".into())]);
            let start = Instant::now();
            ws.send(SHELL, SHELL, open);
            let elapsed = start.elapsed();
            if run >= 10 {
                samples.push(elapsed);
            }
            assert!(text(&ws, "received:month#shown").contains("April"));
            settle(&mut ws);
        }
        samples.sort();
        println!(
            "{label} received month: p50 {:?}, p95 {:?}",
            samples[50], samples[95]
        );
    };
    if let Some(base) = std::env::var_os("MOONFRAME_SIMPLE_BASE") {
        measure("base", Path::new(&base));
    }
    measure(
        "current",
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    );
}
