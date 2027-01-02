//! Headless entry point for hosts without a Moonframe window binary.
use std::process::ExitCode;

#[cfg(unix)]
fn main() -> ExitCode {
    moonframe_chat::workflow::run(std::env::args().skip(1))
}

#[cfg(not(unix))]
fn main() -> ExitCode {
    eprintln!("Headless Simple workflows require macOS or Linux.");
    ExitCode::FAILURE
}
