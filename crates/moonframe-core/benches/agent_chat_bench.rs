//! Times the agent chat drawing again as an answer streams in, at the
//! length a long conversation has, plain and `compact`, with a request
//! waiting on the user, and with a group of tool calls in each turn, two of
//! them of the memory tools (drawn as lines while `app.memories` is there):
//!
//! It also times a key typed in a long draft that names its ten files many
//! times over, and in the same draft with none attached.
//!
//!   cargo bench --locked -p moonframe-core --bench agent_chat_bench
//!
//! `MOONFRAME_CHAT_APP=DIR` loads another copy of `app`, so two versions of
//! the components can be measured back to back with one build.
//!
//! A short request also offers to stop the asking, with a note beside the mode.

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

/// How many times the command that waits repeats itself.
const LONG: usize = 12;
const SHORT: usize = 1;

/// The mode the agent asks in, and one in which it never does.
fn mode() -> Data {
    let choice = |id: &str, name: &str, free: bool| {
        Data::map([
            ("id", id.into()),
            ("name", name.into()),
            ("free", free.into()),
        ])
    };
    Data::map([
        ("id", "mode".into()),
        ("name", "Mode".into()),
        ("send", "mode".into()),
        ("kind", "select".into()),
        ("current", "default".into()),
        ("current_name", "Ask First".into()),
        (
            "choices",
            Data::List(vec![
                choice("default", "Ask First", false),
                choice("acceptEdits", "Accept Edits", false),
                choice("plan", "Plan", false),
                choice("bypassPermissions", "Bypass Permissions", true),
            ]),
        ),
    ])
}

fn request(repeats: usize) -> Data {
    let command = format!(
        "`{} && cargo test`",
        "cd some/folder && make a-target; ".repeat(repeats)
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

/// What an agent did in a turn: files read, a memory found and one saved.
fn tools(turn: usize) -> Data {
    let calls = [
        ("read", "Read src/lib.rs", "one\ntwo"),
        ("execute", "cargo test", "test result: ok"),
        (
            "other",
            "mcp__moonframe-memories__memory_search",
            "[memories 1]",
        ),
        (
            "other",
            "mcp__moonframe-memories__memory_add",
            "[memories 2]",
        ),
    ];
    let items: Vec<Data> = calls
        .iter()
        .map(|(kind, title, detail)| {
            Data::map([
                ("type", "tool".into()),
                ("id", format!("{turn}-{title}").as_str().into()),
                ("kind", (*kind).into()),
                ("title", (*title).into()),
                ("status", "done".into()),
                ("detail", (*detail).into()),
                ("files", Data::List(Vec::new())),
                ("steps", 0.into()),
            ])
        })
        .collect();
    Data::map([
        ("type", "tools".into()),
        ("key", format!("t{turn}").as_str().into()),
        ("title", "Read 1 file, used 3 tools".into()),
        ("status", "done".into()),
        ("count", 4.into()),
        ("failed", 0.into()),
        ("more", 0.into()),
        ("files", Data::List(Vec::new())),
        ("items", Data::List(items)),
    ])
}

fn memories() -> Data {
    let memory = |id: &str| Data::map([("id", id.into()), ("text", "Trains, not flights.".into())]);
    Data::map([("list", Data::List(vec![memory("1"), memory("2")]))])
}

/// The chat as `app.chat` has it, its last answer grown to `length` words;
/// with `asks`, a command so long waits on the user under it, and with `works`,
/// each turn has its tool calls.
fn service(length: usize, asks: Option<usize>, works: bool) -> Data {
    let mut rows = Vec::new();
    for turn in 0..TURNS {
        rows.push(row(
            "user",
            format!("u{turn}"),
            format!("What about number {turn}?"),
        ));
        if works {
            rows.push(tools(turn));
        }
        let words = if turn + 1 == TURNS {
            length
        } else {
            60
        };
        rows.push(row(
            "answer",
            format!("a{turn}"),
            format!("**Answer {turn}** with `code`: {}", "word ".repeat(words)),
        ));
    }
    let view = Data::map([
        ("status", "working".into()),
        ("accepts", true.into()),
        ("mode", mode()),
        ("rows", Data::List(rows)),
        (
            "permissions",
            Data::List(asks.map(request).into_iter().collect()),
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

fn bench(label: &str, compact: bool, asks: Option<usize>, works: bool) -> BenchResult {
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
    if works {
        workspace.set_host("memories", memories());
    }
    let mut samples: Vec<Duration> = Vec::with_capacity(ITERATIONS);
    let mut views = 0;
    for step in 0..WARMUP + ITERATIONS {
        let value = service(step % 200, asks, works);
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
    report(label, samples);
    Ok(())
}

fn report(label: &str, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    let at = |q: f64| samples[((samples.len() as f64 * q) as usize).min(samples.len() - 1)];
    println!(
        "{label} (n={}): p50={:.1?}  p95={:.1?}  p99={:.1?}",
        samples.len(),
        at(0.50),
        at(0.95),
        at(0.99),
    );
}

/// Times what a key typed in a draft of about 8,000 characters costs, with
/// `files` attached and named in it over and over.
fn bench_typing(label: &str, files: usize) -> BenchResult {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = std::env::var_os("MOONFRAME_CHAT_APP").map_or(repo.join("app"), PathBuf::from);
    let shell = tempfile::tempdir()?;
    std::fs::write(
        shell.path().join("main.luau"),
        r#"local chat = use "agent-chat"
return mod { view = function() return chat { id = "bench", chat = "c" } end }"#,
    )?;
    let mut workspace = Workspace::open(Roots::new([app, shell.path().to_owned()]), false);
    workspace.set_host("chat", service(60, None, false));
    let chat = "shell/agent-chat#bench";
    let paths = (0..files)
        .map(|file| format!("/tmp/shot-{file}.png").as_str().into())
        .collect();
    workspace.send(
        chat,
        chat,
        Data::map([("drop", true.into()), ("paths", Data::List(paths))]),
    );
    let line: String = (0..10)
        .map(|file| format!("Use [shot-{file}.png] here. "))
        .collect();
    let draft = line.repeat(30);
    let mut samples: Vec<Duration> = Vec::with_capacity(ITERATIONS);
    for step in 0..WARMUP + ITERATIONS {
        let msg = Data::map([
            ("msg", "draft".into()),
            ("value", format!("{draft}{step}").as_str().into()),
        ]);
        let started = Instant::now();
        workspace.send(chat, chat, msg);
        if step >= WARMUP {
            samples.push(started.elapsed());
        }
    }
    if let Some((owner, problem)) = workspace.problems().into_iter().next() {
        return Err(format!("{label}: {owner}: {problem}").into());
    }
    report(label, samples);
    Ok(())
}

fn main() -> BenchResult {
    println!("=== Agent chat, {TURNS} turns, a word more each time ===");
    bench("plain", false, None, false)?;
    bench("tool calls in each turn", false, None, true)?;
    bench_typing("a key in a long draft, no files", 0)?;
    bench_typing("a key in a long draft, ten files named", 10)?;
    // A copy from before `compact` has only the plain one.
    if std::env::var_os("MOONFRAME_CHAT_PLAIN").is_none() {
        bench("compact", true, None, false)?;
        bench("compact, a long request waiting", true, Some(LONG), false)?;
        bench("compact, a short request waiting", true, Some(SHORT), false)?;
    }
    Ok(())
}
