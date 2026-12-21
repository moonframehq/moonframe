//! One trusted Moonframe workspace per renderer process.
mod ui;

use std::{env, io, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let Some(id) = args.next() else {
        return ExitCode::FAILURE;
    };
    if args.next().is_some() {
        return ExitCode::FAILURE;
    }
    let root = Path::new("/opt/meridian/apps");
    let result = match id.to_str() {
        Some("convert") => ui::serve(
            &root.join("convert"),
            io::stdin().lock(),
            io::stdout().lock(),
        ),
        #[cfg(target_os = "linux")]
        Some(name @ ("tasks" | "tally")) => ui::persistent(&root.join(name), name),
        _ => return ExitCode::FAILURE,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
