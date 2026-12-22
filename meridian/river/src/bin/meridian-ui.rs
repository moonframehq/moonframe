//! One trusted Moonframe workspace per renderer process.
mod ui;

use {
    serde_json::Value,
    std::{env, io, path::Path, process::ExitCode},
};

const CATALOG: &str = include_str!("../../m14/apps.json");

fn valid_id(id: &str) -> bool {
    id.len() <= 24
        && id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !matches!(id, "shutdown" | "shell")
}

fn run() -> Option<io::Result<()>> {
    let mut args = env::args_os().skip(1);
    let arg = args.next()?;
    let requested = arg.to_str()?;
    if args.next().is_some() || !valid_id(requested) {
        return None;
    }

    // registry.py validates the full catalog before compilation. Resolve
    // argv to one catalog entry and only join its exact, validated name.
    let apps: Vec<Value> = serde_json::from_str(CATALOG).ok()?;
    let mut matches = apps.iter().filter(|app| app["id"] == requested);
    let app = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let id = app["id"].as_str()?;
    let root = Path::new("/opt/meridian/apps");
    match (id, app["kind"].as_str()?) {
        #[cfg(target_os = "linux")]
        ("tasks" | "tally", "saved") => Some(ui::persistent(&root.join(id), id)),
        ("notes" | "files" | "tasks" | "tally", _) => None,
        (_, "panel") => Some(ui::serve(
            &root.join(id),
            io::stdin().lock(),
            io::stdout().lock(),
        )),
        _ => None,
    }
}

fn main() -> ExitCode {
    match run() {
        Some(Ok(())) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}
