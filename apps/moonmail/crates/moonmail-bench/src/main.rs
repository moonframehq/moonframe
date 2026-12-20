//! CLI entry point for `moonmail-bench`:
//! - `moonmail-bench run [...]` — run deterministic latency & memory benchmark
//! - `moonmail-bench soak-driver [...]` — continuous IMAP/SMTP/read/search/switch soak driver

// keep-sorted start
mod runner;
mod soak_driver;
// keep-sorted end

use {
    anyhow::{Context, Result, bail},
    std::{path::PathBuf, process::ExitCode, time::Duration},
};

fn next_arg(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String> {
    args.next()
        .with_context(|| format!("Missing value for {flag}"))
}

fn next_usize(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<usize> {
    next_arg(args, flag)?
        .parse()
        .with_context(|| format!("Invalid integer for {flag}"))
}

fn run_subcommand(args: &[String]) -> Result<()> {
    let mut config = runner::RunConfig::default();
    let mut print_json = false;
    let mut iter = args.iter().cloned();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--label" => config.label = next_arg(&mut iter, "--label")?,
            "--messages" => config.messages = next_usize(&mut iter, "--messages")?,
            "--clicks" => config.clicks = next_usize(&mut iter, "--clicks")?,
            "--pages" => config.pages = next_usize(&mut iter, "--pages")?,
            "--out" => config.out = Some(PathBuf::from(next_arg(&mut iter, "--out")?)),
            "--json" => print_json = true,
            "--help" | "-h" => {
                println!(
                    "moonmail-bench run [--label NAME] [--messages N] [--clicks N] [--pages N] [--out FILE] [--json]"
                );
                return Ok(());
            },
            other => bail!("Unknown flag for `run`: {other}"),
        }
    }

    let report = runner::execute(&config)?;
    if print_json || config.out.is_none() {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "label={} messages={} click_p50={:.2}ms click_p95={:.2}ms page_p50={:.2}ms page_p95={:.2}ms rss_start={:.1}MB rss_peak={:.1}MB rss_rest={:.1}MB",
            report.label,
            report.messages,
            report.metrics.click_select_ms.p50_ms,
            report.metrics.click_select_ms.p95_ms,
            report.metrics.list_page_ms.p50_ms,
            report.metrics.list_page_ms.p95_ms,
            report.memory_mb.start_mb,
            report.memory_mb.peak_mb,
            report.memory_mb.rest_mb,
        );
    }
    Ok(())
}

fn soak_subcommand(args: &[String]) -> Result<()> {
    let mut maild_state: Option<PathBuf> = None;
    let mut data_dir: Option<PathBuf> = None;
    let mut duration_secs: u64 = 60;
    let mut cycle_secs: u64 = 15;
    let mut deliver_per_cycle: usize = 2;
    let mut reads_per_cycle: usize = 25;
    let mut leak_kb_per_read: usize = 0;

    let mut iter = args.iter().cloned();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--maild-state" => {
                maild_state = Some(PathBuf::from(next_arg(&mut iter, "--maild-state")?))
            },
            "--data-dir" => data_dir = Some(PathBuf::from(next_arg(&mut iter, "--data-dir")?)),
            "--duration-secs" => duration_secs = next_usize(&mut iter, "--duration-secs")? as u64,
            "--cycle-secs" => cycle_secs = next_usize(&mut iter, "--cycle-secs")? as u64,
            "--deliver-per-cycle" => {
                deliver_per_cycle = next_usize(&mut iter, "--deliver-per-cycle")?
            },
            "--reads-per-cycle" => reads_per_cycle = next_usize(&mut iter, "--reads-per-cycle")?,
            "--leak-kb-per-read" => leak_kb_per_read = next_usize(&mut iter, "--leak-kb-per-read")?,
            "--help" | "-h" => {
                println!(
                    "moonmail-bench soak-driver --maild-state DIR --data-dir DIR [--duration-secs N] [--cycle-secs N] [--deliver-per-cycle N] [--reads-per-cycle N] [--leak-kb-per-read K]"
                );
                return Ok(());
            },
            other => bail!("Unknown flag for `soak-driver`: {other}"),
        }
    }

    let config = soak_driver::SoakConfig {
        maild_state: maild_state.context("--maild-state is required")?,
        data_dir: data_dir.context("--data-dir is required")?,
        duration: Duration::from_secs(duration_secs.max(1)),
        cycle: Duration::from_secs(cycle_secs.max(2)),
        deliver_per_cycle,
        reads_per_cycle,
        leak_kb_per_read,
    };
    soak_driver::execute(&config)
}

fn dispatch() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("run") => run_subcommand(&args[1..]),
        Some("soak-driver") => soak_subcommand(&args[1..]),
        Some("--help" | "-h" | "help") | None => {
            println!(
                "moonmail-bench\n\n  run [...]          Run latency & RSS benchmark and write JSON\n  soak-driver [...]  Drive continuous IMAP/SMTP/read/search/switch soak workload"
            );
            Ok(())
        },
        Some(other) => bail!("Unknown subcommand `{other}`; use --help"),
    }
}

fn main() -> ExitCode {
    match dispatch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("moonmail-bench: {error:#}");
            ExitCode::FAILURE
        },
    }
}
