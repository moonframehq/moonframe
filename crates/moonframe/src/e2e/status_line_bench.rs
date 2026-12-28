//! A frame of Simple's status line, drawn again whole each time: three plain
//! widgets, and the Usage plugin with four services in a wide, a usual and a
//! narrow window; and Report Issue, on from the start, beside the window with
//! no line, which is what Simple drew before it. Run in release:
//!
//!   cargo test --release -p moonframe --lib e2e::status_line_bench -- --ignored --nocapture

use {
    super::{simple_drag::open_simple_with, *},
    moonframe_core::Data,
    std::time::Duration,
};

fn shell(width: u32, left: &str) -> String {
    format!(
        "local status_line = use 'status-line'
        return mod {{ init = function() return {{ log = '' }} end,
            view = function(state) return shell(state, ui.row {{ width = {width}, ui.column {{ grow = true,
                status_line {{ id = 'status', height = 28, left = {{ {left} }}, right = {{ 'three' }} }} }} }}) end }}"
    )
}

/// The default app's status bar: a row region, holding the Usage plugin.
fn region(width: u32) -> String {
    format!(
        "return mod {{ view = function() return ui.column {{ ui.row {{ width = {width}, height = 28,
            ui.region {{ name = 'status', direction = 'row', gap = 'large' }} }} }} end }}"
    )
}

/// Four services, as `app.usage` publishes them.
fn usage() -> Data {
    let service = |id: &str, used: f64, labels: &[&str]| {
        let windows: Vec<Data> = labels
            .iter()
            .map(|label| {
                Data::map([
                    ("title", Data::from(*label)),
                    ("label", Data::from(*label)),
                    ("used", Data::Number(used)),
                    ("left", Data::Number(1. - used)),
                ])
            })
            .collect();
        Data::map([
            ("id", Data::from(id)),
            ("name", Data::from(id)),
            ("icon", Data::from(format!("agent-{id}"))),
            ("used", Data::Number(used)),
            ("severity", Data::from("normal")),
            ("windows", Data::List(windows)),
            ("balances", Data::List(Vec::new())),
            ("sections", Data::List(Vec::new())),
        ])
    };
    let ids = ["copilot", "claude", "codex", "antigravity"];
    Data::map([
        ("host", Data::from("local")),
        ("busy", Data::Bool(false)),
        ("headline", Data::List(ids.map(Data::from).to_vec())),
        (
            "providers",
            Data::List(vec![
                service("copilot", 0.97, &["97% used Premium"]),
                service("claude", 0.21, &["21% used 2d 20h", "0% used Fable"]),
                service("codex", 0.01, &["1% used 6d 2h"]),
                service("antigravity", 0., &[
                    "0% used Claude/GPT 5-hour",
                    "0% used Gemini 5-hour",
                ]),
            ]),
        ),
    ])
}

/// A plugin of `examples/plugins`: its files, what is published for it, and
/// what it is told before the first frame.
struct Plugin {
    name: &'static str,
    files: &'static [&'static str],
    published: Vec<(&'static str, Data)>,
    told: Vec<Data>,
}

fn usage_plugin() -> Plugin {
    Plugin {
        name: "usage",
        files: &["mods/usage/main.luau", "components/usage-chip.luau"],
        published: vec![("usage", usage())],
        told: Vec::new(),
    }
}

/// Report Issue, after a crash, with its panel closed or open and written in.
fn report_plugin(open: bool) -> Plugin {
    let words = "Something went wrong. ".repeat(200);
    let told = [
        Data::from("toggle"),
        Data::map([("msg", Data::from("type")), ("value", Data::from(words))]),
    ];
    Plugin {
        name: "report-issue",
        files: &["mods/report-issue/main.luau"],
        published: vec![(
            "crash",
            Data::map([("message", Data::from("it broke ".repeat(200)))]),
        )],
        told: if open {
            told.to_vec()
        } else {
            Vec::new()
        },
    }
}

/// A line with Report Issue alone at its right, or no line.
fn report(line: bool) -> String {
    let line = if line {
        "status_line { id = 'status', height = 28, left = {}, right = { 'report-issue' } }"
    } else {
        "nil"
    };
    format!(
        "local status_line = use 'status-line'
        return mod {{ init = function() return {{ log = '' }} end,
            view = function(state) return shell(state, ui.row {{ width = 748, ui.column {{ grow = true,
                ui.row {{ height = 300 }}, {line} }} }}) end }}"
    )
}

/// The median and 95th percentile frame of `main`.
fn frames(cx: &mut TestAppContext, main: &str, plugin: Plugin) -> (Duration, Duration) {
    let mut window = open_simple_with(cx, main);
    let to = window._folder.path().to_owned();
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins")
        .join(plugin.name);
    std::fs::create_dir_all(to.join("mods").join(plugin.name)).unwrap();
    for file in plugin.files {
        std::fs::copy(from.join(file), to.join(file)).unwrap();
    }
    let app = window.app.clone();
    window.cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.workspace.reload();
            for (key, value) in plugin.published {
                app.workspace.set_host(key, value);
            }
            for message in plugin.told {
                app.workspace.send(plugin.name, plugin.name, message);
            }
            let problems = app.workspace.problems();
            assert!(problems.is_empty(), "{problems:?}");
            cx.notify();
        })
    });
    window.settle();
    let mut frame = || {
        window.cx.update(|window, cx| {
            app.update(cx, |_, cx| cx.notify());
            let start = std::time::Instant::now();
            window.refresh();
            window.draw(cx).clear(cx);
            start.elapsed()
        })
    };
    for _ in 0..50 {
        frame();
    }
    let mut runs: Vec<Duration> = (0..2000).map(|_| frame()).collect();
    runs.sort();
    (runs[runs.len() / 2], runs[runs.len() * 95 / 100])
}

#[gpui_kit::test]
#[ignore = "a benchmark: run it with --ignored in release"]
fn frames_of_the_status_line(cx: &mut TestAppContext) {
    for (name, main) in [
        ("three plain widgets", shell(748, "'one', 'two'")),
        ("Usage, 1000 wide", shell(1000, "'usage'")),
        ("Usage, 748 wide", shell(748, "'usage'")),
        ("Usage, 420 wide", shell(420, "'usage'")),
        ("Usage in a row region, 748 wide", region(748)),
    ] {
        let (median, p95) = frames(cx, &main, usage_plugin());
        println!("{name}: median frame {median:?}, p95 {p95:?}");
    }
    for (name, line, open) in [
        ("no line, as before Report Issue", false, false),
        ("Report Issue closed", true, false),
        ("Report Issue open, with long words", true, true),
    ] {
        let (median, p95) = frames(cx, &report(line), report_plugin(open));
        println!("{name}: median frame {median:?}, p95 {p95:?}");
    }
}
