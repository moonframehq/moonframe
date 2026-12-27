//! Times `listing` drawing again as the keys move through 500 messages, a
//! fifth of them replies that thread, in both looks, and with a message open.
//!
//!   cargo bench --locked -p moonframe-core --bench listing_bench
//!
//! `MOONFRAME_LISTING_REPO=DIR` loads `app` of another checkout, so two
//! versions can be measured back to back with one build.

use {
    moonframe_core::{Data, Roots, Workspace},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
};

type BenchResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ITERATIONS: usize = 500;
const WARMUP: usize = 50;
const LIST: &str = "shell/listing#mail";

fn source(look: &str) -> String {
    format!(
        r#"local listing = use "listing"
local items = {{}}
for n = 1, 500 do
    local reply = n % 5 == 0
    items[n] = {{ id = `m{{n}}`, from = `Sender {{n % 40}}`, unread = n % 7 == 0,
        subject = if reply then `Re: Subject {{n - 1}}` else `Subject {{n}}`, text = "The start of the message",
        body = string.rep("A line of the message, long enough to wrap in the reader.\n", 40),
        sent = `2026-{{string.format("%02d", 12 - (n - 1) // 50)}}-{{string.format("%02d", 28 - n % 28)}}` }}
end
return mod {{ view = function()
    return listing {{ id = "mail", items = items, look = "{look}" }}
end }}"#
    )
}

fn bench(look: &str, open: bool) -> BenchResult {
    let repo = std::env::var_os("MOONFRAME_LISTING_REPO").map_or(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from,
    );
    let user = tempfile::tempdir()?;
    std::fs::write(user.path().join("main.luau"), source(look))?;
    let roots = Roots::new([repo.join("app"), user.path().to_owned()]);
    let mut workspace = Workspace::open(roots, false);
    if open {
        workspace.send(LIST, LIST, Data::map([("open", "m1".into())]));
    }
    let mut samples: Vec<Duration> = Vec::with_capacity(ITERATIONS);
    for step in 0..WARMUP + ITERATIONS {
        // Down through the list and back up.
        let by = if step / 100 % 2 == 0 {
            1
        } else {
            -1
        };
        let msg = Data::map([("move", Data::Integer(by))]);
        let started = Instant::now();
        workspace.send(LIST, LIST, msg);
        if step >= WARMUP {
            samples.push(started.elapsed());
        }
        workspace.take_outbox();
        workspace.take_requests();
    }
    if let Some((owner, problem)) = workspace.problems().into_iter().next() {
        return Err(format!("{look}: {owner}: {problem}").into());
    }
    samples.sort_unstable();
    let at = |q: f64| samples[((samples.len() as f64 * q) as usize).min(samples.len() - 1)];
    let what = if open {
        "a message open"
    } else {
        "the list alone"
    };
    println!(
        "{look}, {what}: p50={:.1?}  p95={:.1?}  p99={:.1?}",
        at(0.50),
        at(0.95),
        at(0.99),
    );
    Ok(())
}

fn main() -> BenchResult {
    println!("=== Moving through a listing of 500 messages (n={ITERATIONS}) ===");
    for look in ["comfortable", "console"] {
        for open in [false, true] {
            bench(look, open)?;
        }
    }
    Ok(())
}
