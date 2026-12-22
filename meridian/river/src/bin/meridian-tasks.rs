//! Private line protocol for the Meridian guest's GTK adapter.
#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
#[path = "tasks/mod.rs"]
mod tasks;

#[cfg(any(target_os = "linux", all(test, target_os = "macos")))]
fn main() -> std::process::ExitCode {
    use std::{env, ffi::OsStr, io, path::Path, process::ExitCode};

    let home = "/home/meridian";
    if env::args_os().len() != 1 || env::var_os("HOME").as_deref() != Some(OsStr::new(home)) {
        return ExitCode::FAILURE;
    }
    match tasks::serve(
        Path::new("/opt/meridian/tasks"),
        Path::new(home),
        io::stdin().lock(),
        io::stdout().lock(),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(not(any(target_os = "linux", all(test, target_os = "macos"))))]
fn main() -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}
