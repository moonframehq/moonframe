//! Times what a word of an answer costs Simple with several chats open at
//! once: the publication, and every view that ran after it. All of them answer
//! at the same time, each with 40 messages. Then a click from one to the next,
//! and a step of the window being resized. `telegram` is one chat, started from
//! there and not told yet what it can build:
//!
//!   cargo bench --locked -p moonframe-core --bench simple_layouts_bench
//!   cargo bench --locked -p moonframe-core --bench simple_layouts_bench -- beside-2-word
//!
//! `MOONFRAME_SIMPLE_REPO=DIR` loads `app`, `apps` and `examples` of another
//! checkout, so two versions can be measured with one build. One without layouts
//! draws one chat throughout.

use {
    moonframe_core::{AppLayer, Data, Roots, WindowState, Workspace},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ITERATIONS: usize = 150;
const WARMUP: usize = 20;
/// The chats the list has: those not open share their title alone.
const CHATS: usize = 30;
/// The case of a chat from Telegram, which has the layout of any one chat.
const TELEGRAM: &str = "telegram";

fn repo() -> PathBuf {
    std::env::var_os("MOONFRAME_SIMPLE_REPO").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from,
    )
}

fn list(items: impl IntoIterator<Item = Data>) -> Data {
    Data::List(items.into_iter().collect())
}

/// Chat `n`, whose last message grows by a word each `round` while it answers.
fn chat(n: usize, round: usize, answers: bool, unbriefed: bool) -> Data {
    let words =
        "Some words of an answer, as an agent writes them, with `code` and **weight**. ".repeat(6);
    let rows = (0..if answers {
        40
    } else {
        0
    })
        .map(|row| {
            let said = if row == 39 {
                format!("{words}{}", " and then some more".repeat(round % 60))
            } else {
                words.clone()
            };
            Data::map([
                (
                    "type",
                    if row % 2 == 0 {
                        "user"
                    } else {
                        "answer"
                    }
                    .into(),
                ),
                ("key", format!("r{row}").into()),
                ("text", said.into()),
                ("streaming", (row == 39).into()),
            ])
        });
    let status = if answers {
        "working"
    } else {
        "idle"
    };
    Data::map([
        ("id", format!("c{n}").into()),
        ("owner", "shell".into()),
        ("cwd", format!("/mods/window-{n}").into()),
        ("status", "live".into()),
        ("unbriefed", unbriefed.into()),
        (
            "view",
            Data::map([
                ("title", format!("Chat {n}").into()),
                ("status", status.into()),
                ("rows", list(rows)),
            ]),
        ),
    ])
}

fn service(layout: &str, open: usize, round: usize) -> Data {
    let unbriefed = layout == TELEGRAM;
    let layout = if unbriefed {
        "single"
    } else {
        layout
    };
    Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("agents", list(["claude".into()])),
        ("interface", Data::map([("layout", layout.into())])),
        (
            "chats",
            list((1..=CHATS).map(|n| chat(n, round, n <= open, unbriefed))),
        ),
    ])
}

fn sized(width: u32) -> WindowState {
    WindowState {
        size: Some((width, 900)),
        ..WindowState::default()
    }
}

/// Simple with the first `open` chats opened, one after the other.
fn simple(layout: &str, open: usize) -> BenchResult<Workspace> {
    let repo = repo();
    let layer = AppLayer {
        path: repo.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = [
        "examples/projects",
        "examples/plugins/beside",
        "examples/plugins/stacked",
    ]
    .map(|package| repo.join(package))
    .into_iter()
    .filter(|package| package.exists());
    let nobody = std::env::temp_dir().join("moonframe-layouts-bench-no-user");
    let roots = Roots::profile(repo.join("app"), packages, Some(layer), None, nobody);
    let mut workspace = Workspace::open(roots, false);
    workspace.set_window(sized(2000));
    workspace.set_host("chat", service(layout, open, 0));
    for n in 1..=open {
        let ask = Data::map([
            ("n", Data::Integer(i64::try_from(n)?)),
            ("chat", format!("c{n}").into()),
            ("window", Data::Integer(i64::try_from(n)?)),
        ]);
        let topic = Data::map([("topic", "simple/open".into()), ("value", ask)]);
        workspace.send("shell", "shell", topic);
    }
    // Previews of components, which the app draws only in their browser.
    workspace.show_demos(false);
    workspace.take_outbox();
    fine(&workspace)?;
    Ok(workspace)
}

fn fine(workspace: &Workspace) -> BenchResult {
    if workspace.problems().is_empty() {
        return Ok(());
    }
    Err(format!("{:?}", workspace.problems()).into())
}

/// This thread's processor time so far, without what it waited for one, which
/// a busy machine adds to every other time here. Linux only.
fn cpu() -> Option<Duration> {
    let told = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    let spent = told.split(' ').next()?.parse().ok()?;
    Some(Duration::from_nanos(spent))
}

fn time(
    label: &str,
    workspace: &mut Workspace,
    mut act: impl FnMut(&mut Workspace, usize) -> Duration,
) -> BenchResult {
    let mut samples = Vec::with_capacity(ITERATIONS);
    let mut spent = Vec::with_capacity(ITERATIONS);
    for i in 0..WARMUP + ITERATIONS {
        let before = cpu();
        let took = act(workspace, i);
        if i >= WARMUP {
            samples.push(took);
            spent.extend(cpu().zip(before).map(|(after, before)| after - before));
        }
        workspace.take_outbox();
    }
    fine(workspace)?;
    samples.sort_unstable();
    spent.sort_unstable();
    let spent = spent.get(spent.len() / 2).copied().unwrap_or_default();
    let at = |q: usize| samples[(samples.len() * q / 100).min(samples.len() - 1)];
    println!(
        "{label}: p10={:.2?}  p50={:.2?}  p95={:.2?}  processor p50={spent:.2?}",
        at(10),
        at(50),
        at(95)
    );
    Ok(())
}

fn timed(act: impl FnOnce()) -> Duration {
    let started = Instant::now();
    act();
    started.elapsed()
}

/// Whether the case is one of those named on the command line, or none is.
fn wanted(case: &str) -> bool {
    let mut names = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with("--"))
        .peekable();
    names.peek().is_none() || names.any(|name| case.starts_with(&name))
}

fn main() -> BenchResult {
    for (layout, open) in [
        ("single", 1),
        (TELEGRAM, 1),
        ("beside", 1),
        ("beside", 2),
        ("beside", 3),
        ("beside", 4),
        ("stacked", 4),
    ] {
        let case = |act: &str| wanted(&format!("{layout}-{open}-{act}"));
        if !["word", "resize", "click"].into_iter().any(case) {
            continue;
        }
        let mut workspace = simple(layout, open)?;
        let talk = |n: &usize| {
            workspace
                .slot(&format!("shell/agent-chat#talk-{n}"))
                .is_some()
        };
        let drawn = (1..=open).filter(talk).count();
        let label = format!("{layout}, {open} open, {drawn} drawn");
        if case("word") {
            time(
                &format!("{label}: a word in each"),
                &mut workspace,
                |workspace, i| {
                    let next = service(layout, open, i + 1);
                    timed(|| {
                        workspace.set_host("chat", next);
                    })
                },
            )?;
        }
        if case("resize") {
            time(
                &format!("{label}: a step of a resize"),
                &mut workspace,
                |workspace, i| {
                    let width = 1800 + u32::try_from(i % 200).unwrap_or(0);
                    timed(|| {
                        workspace.set_window(sized(width));
                    })
                },
            )?;
        }
        if open > 1 && case("click") {
            time(
                &format!("{label}: a click on another"),
                &mut workspace,
                |workspace, i| {
                    let n = i64::try_from(i % open + 1).unwrap_or(1);
                    let click = Data::map([("sheet", Data::Integer(n))]);
                    timed(|| {
                        workspace.send("shell", "shell", click);
                    })
                },
            )?;
        }
    }
    Ok(())
}
