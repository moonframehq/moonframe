//! Measures the hot paths added for modifier-gated pane moves (`carry_on`,
//! `app.modifiers`, `Pointer` carry/accept message construction, and the
//! check that keeps a received window's drags within it):
//!
//!   cargo bench --locked -p moonframe-core --bench carry_modifiers_bench

use {
    moonframe_core::{CarryEndPhase, CarryPhase, Data, Held, Pointer, Travel, Workspace},
    std::{
        collections::BTreeMap,
        fs,
        path::Path,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

struct Stats {
    p50: Duration,
    p95: Duration,
    p99: Duration,
    max: Duration,
}

fn summarize(samples: &mut [Duration]) -> Stats {
    if samples.is_empty() {
        return Stats {
            p50: Duration::ZERO,
            p95: Duration::ZERO,
            p99: Duration::ZERO,
            max: Duration::ZERO,
        };
    }
    samples.sort_unstable();
    let at = |pct: f64| {
        let len = samples.len();
        let idx = (((len as f64) * pct).ceil() as usize).saturating_sub(1);
        samples[idx.min(len - 1)]
    };
    Stats {
        p50: at(0.50),
        p95: at(0.95),
        p99: at(0.99),
        max: samples[samples.len() - 1],
    }
}

fn fmt_dur(d: Duration) -> String {
    let micros = d.as_secs_f64() * 1_000_000.0;
    if micros >= 1_000.0 {
        format!("{:.2} ms", micros / 1_000.0)
    } else {
        format!("{micros:.1} us")
    }
}

fn write_file(root: &Path, rel: &str, contents: &str) -> BenchResult {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)?;
    Ok(())
}

fn setup_workspace(carry_on: bool) -> BenchResult<(tempfile::TempDir, Workspace)> {
    let dir = tempfile::tempdir()?;
    let carry_clause = if carry_on {
        r#", carry_on = "secondary", carry_label = "zsh ~", carry_end = { kind = "end" }"#
    } else {
        ""
    };
    let panes = format!(
        r#"return mod {{
            init = function() return {{ seq = 0 }} end,
            update = function(state, msg)
                if msg == "tick" then state.seq += 1 end
                return state
            end,
            view = function(state, app)
                local movable = {movable}
                return ui.column {{
                    grow = true,
                    ui.text {{ tostring(state.seq) .. ":" .. tostring(movable) }},
                    ui.row {{
                        grow = true,
                        ui.column {{ grow = true, carry = {{ pane = "p1" }}{carry_clause}, accept = {{ kind = "drop", target = "p1" }}, ui.text "p1" }},
                        ui.column {{ grow = true, carry = {{ pane = "p2" }}{carry_clause}, accept = {{ kind = "drop", target = "p2" }}, ui.text "p2" }},
                        ui.column {{ grow = true, carry = {{ pane = "p3" }}{carry_clause}, accept = {{ kind = "drop", target = "p3" }}, ui.text "p3" }},
                        ui.column {{ grow = true, carry = {{ pane = "p4" }}{carry_clause}, accept = {{ kind = "drop", target = "p4" }}, ui.text "p4" }},
                    }},
                }}
            end,
        }}"#,
        movable = if carry_on {
            "app.modifiers.secondary"
        } else {
            "false"
        },
    );
    write_file(
        dir.path(),
        "main.luau",
        r#"return mod { view = function() return ui.column { grow = true, ui.mount "panes" } end }"#,
    )?;
    write_file(dir.path(), "mods/panes/main.luau", &panes)?;
    for i in 0..9 {
        write_file(
            dir.path(),
            &format!("mods/bystander_{i}/main.luau"),
            &format!(r#"return mod {{ view = function() return ui.text "bystander-{i}" end }}"#),
        )?;
    }
    let workspace = Workspace::open(dir.path(), false);
    if !workspace.problems().is_empty() {
        return Err(format!("workspace problems: {:?}", workspace.problems()).into());
    }
    Ok((dir, workspace))
}

fn bench_view_eval(label: &str, carry_on: bool) -> BenchResult {
    let (_dir, mut workspace) = setup_workspace(carry_on)?;
    let iterations = 1_000usize;
    for _ in 0..50 {
        workspace.send("panes", "panes", Data::from("tick"));
    }
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let t0 = Instant::now();
        workspace.send("panes", "panes", Data::from("tick"));
        samples.push(t0.elapsed());
    }
    let stats = summarize(&mut samples);
    println!(
        "{label} (n={iterations}): p50={}  p95={}  p99={}  max={}",
        fmt_dur(stats.p50),
        fmt_dur(stats.p95),
        fmt_dur(stats.p99),
        fmt_dur(stats.max),
    );
    Ok(())
}

fn bench_modifier_toggle() -> BenchResult {
    let (_dir, mut workspace) = setup_workspace(true)?;
    let cmd = Held {
        cmd: true,
        secondary: true,
        ..Held::default()
    };
    let none = Held::default();
    for _ in 0..50 {
        workspace.set_modifiers(cmd);
        workspace.set_modifiers(none);
    }
    let iterations = 1_000usize;
    let views_before = workspace.views_run();
    let mut samples = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let next = if i % 2 == 0 {
            cmd
        } else {
            none
        };
        let t0 = Instant::now();
        let changed = workspace.set_modifiers(next);
        std::hint::black_box(changed);
        samples.push(t0.elapsed());
    }
    let views_delta = workspace.views_run() - views_before;
    let stats = summarize(&mut samples);
    println!(
        "[2] Workspace::set_modifiers toggle (n={iterations}, views_run={views_delta}/{}): p50={}  p95={}  p99={}  max={}",
        iterations,
        fmt_dur(stats.p50),
        fmt_dur(stats.p95),
        fmt_dur(stats.p99),
        fmt_dur(stats.max),
    );
    Ok(())
}

fn bench_pointer_messages() -> BenchResult {
    let pointer = Pointer {
        accept: Some(Data::Map(BTreeMap::from([
            ("action".to_owned(), Data::from("pane_drop")),
            ("target".to_owned(), Data::from("p3")),
        ]))),
        carry_end: Some(Data::Map(BTreeMap::from([(
            "action".to_owned(),
            Data::from("carry_end"),
        )]))),
        ..Pointer::default()
    };
    let carried = Data::Map(BTreeMap::from([
        ("pane".to_owned(), Data::from("p1")),
        ("scope".to_owned(), Data::from("~")),
    ]));
    let travel = Travel {
        x: 0.25,
        y: 0.5,
        dx: 0.0,
        dy: 0.0,
        width: 400.0,
        height: 300.0,
    };
    let held = Held {
        cmd: true,
        secondary: true,
        ..Held::default()
    };
    let iterations = 10_000usize;
    let mut samples = Vec::with_capacity(iterations);
    for i in 0..iterations {
        let t0 = Instant::now();
        let msg = pointer.accept_message(
            CarryPhase::Over,
            &carried,
            "panes",
            &travel,
            held,
            i % 10 == 0,
        );
        let end = pointer.carry_end_message(CarryEndPhase::Drop, &carried, 120.0, 80.0, held);
        std::hint::black_box((msg, end));
        samples.push(t0.elapsed());
    }
    let stats = summarize(&mut samples);
    println!(
        "[3] Pointer::accept_message + carry_end_message (n={iterations}): p50={}  p95={}  p99={}  max={}",
        fmt_dur(stats.p50),
        fmt_dur(stats.p95),
        fmt_dur(stats.p99),
        fmt_dur(stats.max),
    );
    Ok(())
}

/// `entries::carries_to`, which each move over an accepting element and each
/// drop run before anything is sent. Timed per 1,000 calls, as one call is
/// below the clock's resolution.
fn bench_carries_to() -> BenchResult {
    let pairs = [
        ("shell/panes#main", "shell/panes#side/tabs#top"),
        (
            "received:example-move",
            "received:example-move/kanban-column#todo",
        ),
        ("received:example-move/board-card#van", "shell"),
        ("demo:x/received:trip#1/tabs#top", "demo:x/received:trip#1"),
    ];
    let (iterations, batch) = (2_000usize, 1_000usize);
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let t0 = Instant::now();
        for i in 0..batch {
            let (from, to) = pairs[i % pairs.len()];
            std::hint::black_box(moonframe_core::entries::carries_to(
                std::hint::black_box(from),
                std::hint::black_box(to),
            ));
        }
        samples.push(t0.elapsed());
    }
    let stats = summarize(&mut samples);
    println!(
        "[4] entries::carries_to x{batch} (n={iterations}): p50={}  p95={}  p99={}  max={}",
        fmt_dur(stats.p50),
        fmt_dur(stats.p95),
        fmt_dur(stats.p99),
        fmt_dur(stats.max),
    );
    Ok(())
}

fn main() -> BenchResult {
    println!("=== moonframe-core carry & modifiers benchmark ===");
    bench_view_eval("[1a] 4-pane view eval (plain carry)", false)?;
    bench_view_eval("[1b] 4-pane view eval (carry_on + app.modifiers)", true)?;
    bench_modifier_toggle()?;
    bench_pointer_messages()?;
    bench_carries_to()?;
    Ok(())
}
