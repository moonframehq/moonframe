//! Opt-in desktop workbench. See examples/desktop-workbench/README.md.
#[cfg(unix)]
#[path = "desktop_workbench/host.rs"]
mod host;

#[cfg(unix)]
fn main() -> Result<std::process::ExitCode, Box<dyn std::error::Error>> {
    host::run()
}

#[cfg(not(unix))]
fn main() {
    eprintln!("The workbench needs the Unix desktop playback transport.");
}
