//! Times the agent chat drawing again as an answer streams in, at the
//! length a long conversation has, plain and `compact`, and with a request
//! waiting on the user:
//!
//!   cargo bench --locked -p moonframe-core --bench agent_chat_bench
//!
//! `MOONFRAME_CHAT_APP=DIR` loads another copy of `app`, so two versions of
//! the components can be measured back to back with one build.

use {
    moonframe_core::{Data, Roots, Workspace},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ITERATIONS: usize = 1_000;
const WARMUP: usize = 100;
/// The provider shares the last entries of a chat; this many turns.
const TURNS: usize = 40;

fn row(kind: &str, key: String, text: String) -> Data {
    Data::map([
        ("type", kind.into()),
        ("key", key.as_str().into()),
        ("text", text.as_str().into()),
    ])
}

fn request() -> Data {
    let command = format!(
        "`{} && cargo test`",
        "cd some/folder && make a-target; ".repeat(12)
    );
    let option = |id: &str, name: &str, kind: &str, allows: bool| {
        Data::map([
            ("id", id.into()),
            ("name", name.into()),
            ("kind", kind.into()),
            ("allows", allows.into()),
        ])
    };
    Data::map([
        ("id", 7.into()),
        ("title", command.as_str().into()),
        ("tool", command.as_str().into()),
        (
            "options",
            Data::List(vec![
                option("once", "Yes", "allow_once", true),
                option("always", "Yes, and don't ask again", "allow_always", true),
                option("no", "No", "reject_once", false),
            ]),
        ),
    ])
}

/// The chat as `app.chat` has it, its last answer grown to `length` words;
/// with `asks`, a long command waits on the user under it.
fn service(length: usize, asks: bool) -> Data {
    let mut rows = Vec::new();
    for turn in 0..TURNS {
        rows.push(row(
            "user",
            format!("u{turn}"),
            format!("What about number {turn}?"),
        ));
        let words = if turn + 1 == TURNS {
            length
        } else {
            60
        };
        rows.push(row(
            "assistant",
            format!("a{turn}"),
            format!("**Answer {turn}** with `code`: {}", "word ".repeat(words)),
        ));
    }
    let view = Data::map([
        ("status", "working".into()),
        ("accepts", true.into()),
        ("rows", Data::List(rows)),
        (
            "permissions",
            Data::List(asks.then(request).into_iter().collect()),
        ),
    ]);
    let chat = Data::map([
        ("id", "c".into()),
        ("agent", "claude".into()),
        ("status", "live".into()),
        ("view", view),
    ]);
    Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("chats", Data::List(vec![chat])),
    ])
}

fn bench(label: &str, compact: bool, asks: bool) -> BenchResult {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = std::env::var_os("MOONFRAME_CHAT_APP").map_or(repo.join("app"), PathBuf::from);
    let shell = tempfile::tempdir()?;
    std::fs::write(
        shell.path().join("main.luau"),
        format!(
            r#"local chat = use "agent-chat"
return mod {{ view = function() return chat {{ id = "bench", chat = "c", {} }} end }}"#,
            if compact {
                "compact = true"
            } else {
                ""
            }
        ),
    )?;
    let mut workspace = Workspace::open(Roots::new([app, shell.path().to_owned()]), false);
    let mut samples: Vec<Duration> = Vec::with_capacity(ITERATIONS);
    let mut views = 0;
    for step in 0..WARMUP + ITERATIONS {
        let value = service(step % 200, asks);
        let started = Instant::now();
        let drawn = workspace.set_host("chat", value);
        if step >= WARMUP {
            samples.push(started.elapsed());
            views += drawn;
        }
    }
    if let Some((owner, problem)) = workspace.problems().into_iter().next() {
        return Err(format!("{label}: {owner}: {problem}").into());
    }
    if views == 0 {
        return Err(format!("{label}: the chat never drew again").into());
    }
    samples.sort_unstable();
    let at = |q: f64| samples[((samples.len() as f64 * q) as usize).min(samples.len() - 1)];
    println!(
        "{label} (n={}): p50={:.1?}  p95={:.1?}  p99={:.1?}",
        samples.len(),
        at(0.50),
        at(0.95),
        at(0.99),
    );
    Ok(())
}

fn main() -> BenchResult {
    println!("=== Agent chat, {TURNS} turns, a word more each time ===");
    bench("plain", false, false)?;
    // A copy from before `compact` has only the plain one.
    if std::env::var_os("MOONFRAME_CHAT_PLAIN").is_none() {
        bench("compact", true, false)?;
        bench("compact, a long request waiting", true, true)?;
    }
    Ok(())
}
