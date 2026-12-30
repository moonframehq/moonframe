//! What a frame of Simple's Metrics plugin costs: the page with every bar
//! and memory point of a span filled, drawn again as it is, and with a new
//! answer of the provider, its views built again. Simple without the plugin,
//! on the page it opens on, is there to compare. Run in release:
//!
//!   cargo test --release -p moonframe --all-features --lib e2e::metrics_frame_bench -- --ignored --nocapture

use {
    super::*,
    moonframe_core::{AppLayer, Data, Roots, SHELL},
    serde_json::{Value, json},
    std::time::{Duration, Instant},
};

const PAGE: &str = "metrics#shown";
const FRAMES: usize = 501;

/// Each range with its bars and the most memory points it has, as `page.rs`
/// of moonframe-metrics makes them.
const RANGES: &[(&str, i64, i64)] = &[("24h", 24, 49), ("7d", 7, 43), ("30d", 30, 61)];

/// An answer with nothing empty; `turn` makes one differ from the next.
fn told(range: &str, bars: i64, points: i64, turn: i64) -> Data {
    let agents = ["claude", "codex", "pi"]
        .map(|id| json!({ "id": id, "name": id, "tokens": 90_000_000 + turn }));
    let buckets: Vec<Value> = (1..=bars)
        .map(|at| {
            json!({ "label": format!("d{at}"), "title": format!("Day {at}"), "turns": at + turn,
                    "tokens": [at * 900_000 + turn, at * 400_000, at * 90_000] })
        })
        .collect();
    let part = |most: i64| -> Vec<i64> { (0..points).map(|at| most + (at * 37) % most).collect() };
    let labels: Vec<Value> = (1..=points)
        .step_by(15)
        .map(|index| json!({ "index": index, "text": "Mon" }))
        .collect();
    // More ways to do things than are shown.
    let actions: Vec<Value> = (0..60)
        .map(
            |at| json!({ "module": format!("mod-{at}"), "name": "pick", "count": 200 - at + turn }),
        )
        .collect();
    let titles: Vec<String> = (0..points).map(|at| format!("Monday, {at}")).collect();
    moonframe_providers::from_json(&json!({ "metrics": {
        "range": range,
        "agents": agents,
        "buckets": buckets,
        "tokens": { "new": 280_000_000 + turn, "cached": 4_160_000_000_i64, "share": 0.937,
                    "before": 350_000_000, "cost": 1240.5, "unpriced": 1 },
        "turns": { "count": 280 + turn, "before": 140, "median": 48_000 },
        "memory": {
            "now": 4812, "parts": { "agents": 4000, "app": 780, "helpers": 32 }, "peak": 9140, "at": "Monday",
            "points": { "agents": part(4000), "app": part(780), "helpers": part(32) },
            "titles": titles, "labels": labels, "bands": [{ "from": 1, "to": 4 }],
        },
        "actions": actions,
    } }))
    .unwrap()
}

fn simple(cx: &mut TestAppContext, plugin: bool) -> Window<'_> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let user = tempfile::tempdir().unwrap();
    let mut packages = vec![root.join("examples/projects")];
    if plugin {
        packages.push(root.join("examples/plugins/metrics"));
    }
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        packages,
        Some(app),
        None,
        user.path().join("user"),
    );
    let mut window = open_with_root(
        cx,
        Workspace::open(roots, false),
        user,
        Registry::default(),
        Natives::default(),
        Root::new,
    );
    window.settle();
    window
}

fn send(window: &mut Window<'_>, from: &str, to: &str, msg: Data) {
    let app = window.app.clone();
    window.cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.workspace.send(from, to, msg);
            cx.notify();
        })
    });
}

/// Frames drawn whole, each after `answer` when there is one, and how long
/// of each the answer took: the page's update and the views it woke.
fn frames(window: &mut Window<'_>, what: &str, answer: Option<&dyn Fn(i64) -> Data>) {
    let app = window.app.clone();
    let mut frame = |index: usize| {
        window.cx.update(|window, cx| {
            let msg = answer.map(|answer| answer((index % 2) as i64));
            let start = Instant::now();
            if let Some(msg) = msg {
                app.update(cx, |app, cx| {
                    app.workspace.send("provider:metrics", PAGE, msg);
                    cx.notify();
                });
            }
            let views = start.elapsed();
            window.refresh();
            window.draw(cx).clear(cx);
            (views, start.elapsed())
        })
    };
    for index in 1..=21 {
        frame(index);
    }
    let (views, whole): (Vec<_>, Vec<_>) = (0..FRAMES).map(frame).unzip();
    // The quickest says the most on a busy machine.
    let [least, median, high] = spread(whole);
    let [quick, views, _] = spread(views);
    println!(
        "{what}: least {least:.2?} (views {quick:.2?}), median {median:.2?} (views {views:.2?}), 95th {high:.2?}"
    );
}

fn spread(mut times: Vec<Duration>) -> [Duration; 3] {
    times.sort();
    [0, times.len() / 2, times.len() * 95 / 100].map(|at| times[at])
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_without_the_plugin(cx: &mut TestAppContext) {
    let mut window = simple(cx, false);
    frames(&mut window, "Simple, no plugin", None);
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_metrics(cx: &mut TestAppContext) {
    let mut window = simple(cx, true);
    frames(&mut window, "Simple, Metrics on but not shown", None);
    let app = window.app.clone();
    window.cx.update(|_, cx| {
        app.update(cx, |app, _| {
            let available = Data::map([("available", true.into())]);
            app.workspace.set_host("metrics", available);
        })
    });
    let open = Data::map([("activity", "metrics".into())]);
    send(&mut window, SHELL, SHELL, open);
    for &(range, bars, points) in RANGES {
        let pick = Data::map([("range", range.into())]);
        send(&mut window, PAGE, PAGE, pick);
        send(
            &mut window,
            "provider:metrics",
            PAGE,
            told(range, bars, points, 0),
        );
        window.settle();
        let drawn = simple_drag::drawn(&mut window, PAGE);
        assert!(drawn.contains("Most used actions"), "the page is not drawn");
        frames(&mut window, &format!("Metrics {range}, as it is"), None);
        let answer = |turn| told(range, bars, points, turn);
        frames(
            &mut window,
            &format!("Metrics {range}, a new answer"),
            Some(&answer),
        );
    }
}
