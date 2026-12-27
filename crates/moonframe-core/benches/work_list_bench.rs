//! Times `work-list` drawing again, with as many items as `account-work` lists
//! at most, in both looks: as a chat's answer streams (which tells how each
//! item's chat is), as the keys move through it, and as a filter changes.
//!
//!   cargo bench --locked -p moonframe-core --bench work_list_bench
//!
//! `MOONFRAME_WORK_LIST_REPO=DIR` loads `app` of another checkout, so two
//! versions can be measured back to back with one build.

use {
    moonframe_core::{Data, Roots, SHELL, Workspace},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ITERATIONS: usize = 1_000;
const WARMUP: usize = 100;
const LIST: &str = "shell/work-list#w";

fn source(look: &str) -> String {
    format!(
        r#"local work_list = use "work-list"
local items = {{}}
for n = 1, 200 do
    local late = n % 5 == 0
    items[n] = {{ id = `acme/app#{{n}}`, ref = `#{{n}}`, title = `Change number {{n}} to the app`,
        why = if late then "Checks failed" else "Approved, checks passed", tone = if late then "danger" else "success",
        stage = if n % 3 == 0 then "waiting" else "you", also = if late then "failing" else nil, act = "Look", age = "3d" }}
end
return mod {{ view = function()
    return work_list {{ id = "w", scope = "bench", title = "Pull requests", look = "{look}", items = items, stages = {{
        {{ id = "you", title = "Needs you", tone = "accent" }}, {{ id = "failing", title = "Failing", tone = "danger", filter = true }},
        {{ id = "working", title = "In progress", working = true }}, {{ id = "waiting", title = "Waiting" }} }} }}
end }}"#
    )
}

/// Ten items have a chat, of which `c1` streams.
fn chats() -> Data {
    Data::map((1..=10).map(|n| {
        let chat = Data::from(format!("c{n}").as_str());
        (format!("bench:acme/app#{n}"), chat)
    }))
}

fn service(words: usize) -> Data {
    let chats = (1..=50).map(|n| {
        let count = if n == 1 {
            words
        } else {
            20
        };
        let view = Data::map([
            ("title", format!("Chat {n}").as_str().into()),
            ("status", "working".into()),
            ("text", "word ".repeat(count).as_str().into()),
        ]);
        Data::map([("id", format!("c{n}").as_str().into()), ("view", view)])
    });
    Data::map([
        ("available", true.into()),
        ("chats", Data::List(chats.collect())),
    ])
}

/// What happens to the list, made before it is timed.
enum Act {
    Say(Data),
    Chats(Data),
}

fn bench(label: &str, look: &str, next: impl Fn(usize) -> Act) -> BenchResult {
    let repo = std::env::var_os("MOONFRAME_WORK_LIST_REPO").map_or(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from,
    );
    let user = tempfile::tempdir()?;
    std::fs::write(user.path().join("main.luau"), source(look))?;
    let roots = Roots::new([repo.join("app"), user.path().to_owned()]);
    let mut workspace = Workspace::open(roots, false);
    workspace.send(SHELL, "topic:work/chats", chats());
    workspace.set_host("chat", service(1));
    let mut samples: Vec<Duration> = Vec::with_capacity(ITERATIONS);
    for step in 0..WARMUP + ITERATIONS {
        let act = next(step);
        let started = Instant::now();
        let drew = match act {
            Act::Say(msg) => {
                workspace.send(LIST, LIST, msg);
                true
            },
            Act::Chats(chats) => workspace.set_host("chat", chats) > 0,
        };
        if step >= WARMUP {
            samples.push(started.elapsed());
        }
        if !drew {
            return Err(format!("{label}: nothing drew again").into());
        }
        workspace.take_outbox();
        workspace.take_requests();
    }
    if let Some((owner, problem)) = workspace.problems().into_iter().next() {
        return Err(format!("{label}: {owner}: {problem}").into());
    }
    samples.sort_unstable();
    let at = |q: f64| samples[((samples.len() as f64 * q) as usize).min(samples.len() - 1)];
    println!(
        "{label}, {look}: p50={:.1?}  p95={:.1?}  p99={:.1?}",
        at(0.50),
        at(0.95),
        at(0.99),
    );
    Ok(())
}

fn main() -> BenchResult {
    println!("=== A work list of 200 items (n={ITERATIONS}) ===");
    for look in ["comfortable", "compact"] {
        bench("a chat's answer streams", look, |step| {
            Act::Chats(service(step % 200 + 2))
        })?;
        bench("a key moves the selection", look, |step| {
            // Down through the list and back up.
            let by = if step / 100 % 2 == 0 {
                1
            } else {
                -1
            };
            Act::Say(Data::map([("move", Data::Integer(by))]))
        })?;
        bench("a filter changes", look, |_| {
            Act::Say(Data::map([("only", "failing".into())]))
        })?;
    }
    Ok(())
}
