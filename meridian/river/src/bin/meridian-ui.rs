//! One trusted Moonframe workspace per renderer process.
mod ui;

use std::{env, io, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let Some(id) = args.next() else {
        return ExitCode::FAILURE;
    };
    if args.next().is_some() || !matches!(id.to_str(), Some("convert" | "tally")) {
        return ExitCode::FAILURE;
    }
    let root = Path::new("/opt/meridian/apps").join(id);
    match ui::serve(&root, io::stdin().lock(), io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
