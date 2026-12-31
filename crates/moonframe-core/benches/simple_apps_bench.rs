//! Times a letter typed on Simple's Apps page, in its search and in the one
//! of Improve an app, by how many saved UIs with pictures there are:
//!
//!   cargo bench --locked -p moonframe-core --bench simple_apps_bench
//!
//! `MOONFRAME_SIMPLE_BASE=DIR` has another checkout's `app`, `apps` and
//! `examples` timed beside these, letter by letter, so a busy machine slows
//! both alike. It times the views, not their painting.

use {
    moonframe_core::{AppLayer, Data, Roots, SHELL, WindowState, Workspace},
    std::{
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
};

#[path = "../tests/support/simple.rs"]
mod simple;
#[path = "../tests/support/simple_manifest.rs"]
mod simple_manifest;

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ROUNDS: usize = 40;
const WARMUP: usize = 4;
/// The boxes of each picture; a sketch has 160 at most.
const MARKS: usize = 100;
/// What is typed, a letter at a time: every saved UI's name has it.
const WORD: &str = "trip";

const PAGE: &str = "shell/apps-page#apps";
const IMPROVE: &str = "shell/apps-page#apps/improve-picker#improve";

fn saved(count: usize, pictures: bool) -> Data {
    let marks: String = (0..MARKS)
        .map(|at| format!("{},{},200,12,secondary;", at % 7 * 90, at * 6))
        .collect();
    let list = (1..=count).map(|number| {
        let mut one = vec![
            ("id", format!("saved-{number}").as_str().into()),
            ("name", format!("Trip {number}").as_str().into()),
        ];
        if pictures {
            one.push((
                "sketch",
                Data::map([
                    ("width", Data::Integer(880)),
                    ("height", Data::Integer(604)),
                    ("marks", marks.as_str().into()),
                ]),
            ));
        }
        Data::map(one)
    });
    Data::List(list.collect())
}

fn open(repo: &Path, user: &Path, count: usize, place: &str) -> BenchResult<Workspace> {
    let plugins = simple::defaults(repo)?;
    let mut workspace = simple::open(repo, user, plugins.iter().map(String::as_str))?;
    workspace.set_window(WindowState {
        size: Some((1180, 760)),
        ..WindowState::default()
    });
    let service = [("available", true.into()), ("saved", saved(count, false))];
    workspace.set_host("chat", Data::map(service));
    workspace.send(SHELL, SHELL, Data::map([("apps", place.into())]));
    let answer = [
        ("action", "list_ui".into()),
        ("ok", true.into()),
        ("list", saved(count, true)),
    ];
    workspace.send("provider:chat", PAGE, Data::map(answer));
    Ok(workspace)
}

fn bench(repos: &[(&str, PathBuf)], count: usize, place: &str, to: &str) -> BenchResult {
    let user = tempfile::tempdir()?;
    let mut sides = Vec::new();
    for (name, repo) in repos {
        let workspace = open(repo, &user.path().join(name), count, place)?;
        sides.push((*name, workspace, Vec::<Duration>::new()));
    }
    for round in 0..WARMUP + ROUNDS {
        for end in 1..=WORD.len() {
            for (_, workspace, samples) in &mut sides {
                let msg = [("msg", "query".into()), ("value", WORD[..end].into())];
                let started = Instant::now();
                workspace.send(to, to, Data::map(msg));
                if round >= WARMUP {
                    samples.push(started.elapsed());
                }
                workspace.take_outbox();
                workspace.take_requests();
            }
        }
    }
    for (name, workspace, mut samples) in sides {
        if let Some((owner, problem)) = workspace.problems().into_iter().next() {
            return Err(format!("{name}: {owner}: {problem}").into());
        }
        samples.sort_unstable();
        println!(
            "{place}, {count} saved UIs, {name}: p50={:.2?}  p95={:.2?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100],
        );
    }
    Ok(())
}

fn main() -> BenchResult {
    let mut repos = vec![(
        "here",
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
    )];
    if let Some(base) = std::env::var_os("MOONFRAME_SIMPLE_BASE") {
        repos.insert(0, ("base", base.into()));
    }
    // The page of a checkout that drew them all ran out of memory with 200.
    let counts: &[usize] = if repos.len() > 1 {
        &[10, 50]
    } else {
        &[10, 50, 200]
    };
    for &count in counts {
        bench(&repos, count, "apps", PAGE)?;
        bench(&repos, count, "improve", IMPROVE)?;
    }
    Ok(())
}
