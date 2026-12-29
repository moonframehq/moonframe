//! Time opening a received month calendar from history, including the shell
//! update and Luau view construction, excluding disk, provider and GPU work.
//! Set MOONFRAME_SIMPLE_BASE to a checkout with app, apps/simple and
//! examples/projects to run both sets of views in the same release binary.

use {super::*, crate::entries::Entries, std::time::Instant};

#[test]
#[ignore = "cargo test --release -p moonframe-core received_ui_cost -- --ignored --nocapture"]
fn received_ui_cost() {
    measure_open("window", MONTH);
    let tabs = MONTH.replacen(
        "return mod {",
        r#"return mod { tab = { title = "Calendar", props = { window = false,
            tabs = { { id = "month", title = "Month" } } } },"#,
        1,
    );
    measure_open("tabs", &tabs);
}

fn visible(ws: &Workspace) -> String {
    ws.drawn_text(&crate::TextOf::Mod(SHELL.into())).unwrap()
}

fn measure_open(layout: &str, source: &str) {
    let user = folder();
    let copy = tempfile::tempdir().unwrap();
    write(copy.path(), "window/main.luau", source);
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
            // History alone can leave the previous tab mounted on older shells.
            ws.send(SHELL, SHELL, "new".into());
            ws.send(SHELL, SHELL, "history".into());
            settle(&mut ws);
            assert!(!visible(&ws).contains("6 x 400"));
            let open = map([("copy", "month".into())]);
            let start = Instant::now();
            ws.send(SHELL, SHELL, open);
            let elapsed = start.elapsed();
            if run >= 10 {
                samples.push(elapsed);
            }
            assert!(visible(&ws).contains("6 x 400"));
            settle(&mut ws);
        }
        samples.sort();
        println!(
            "{label} received month ({layout}): p50 {:?}, p95 {:?}",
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

#[test]
fn a_tabs_only_copy_uses_the_main_area_even_in_a_narrow_window() {
    let user = folder();
    let copy = tempfile::tempdir().unwrap();
    write(
        copy.path(),
        "window/main.luau",
        r#"return mod {
            tab = { title = "Trip", props = { window = false, tabs = {
                { id = "plan", title = "Plan" }, { id = "cost", title = "Cost" },
            } } },
            view = function(_, app, props)
                return ui.text(`tab {props and props.tab} chat {tostring(app.chat)}`)
            end,
        }"#,
    );
    let entries = Entries::default();
    entries
        .add_received("trip", copy.path().join("window"))
        .unwrap();
    let mut ws = Workspace::open(entries.apply(roots(user.path())), false);
    simple_plugins::sized(&mut ws, 500, 480);
    let item = map([
        ("id", "trip".into()),
        ("title", "Trip".into()),
        ("window", true.into()),
        ("messages", Data::List(vec![])),
    ]);
    ws.set_host("chat", map([("copies", Data::List(vec![item]))]));
    ws.send(SHELL, SHELL, map([("copy", "trip".into())]));
    let tabs = "shell/side-panel#received-tabs";
    assert!(!visible(&ws).contains("A copy someone sent"));
    assert!(ws.slot("received:trip#shown").is_none());
    assert!(visible(&ws).contains("tab cost chat nil"));
    ws.send(tabs, tabs, map([("select", "chat-plan".into())]));
    simple_plugins::sized(&mut ws, 1200, 760);
    assert!(visible(&ws).contains("tab plan chat nil"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
