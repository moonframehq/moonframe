#[cfg(any(target_os = "linux", target_os = "macos"))]
mod worker;

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn main() -> std::io::Result<()> {
    worker::serve()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn main() -> std::process::ExitCode {
    eprintln!("simple-worker requires Linux or macOS");
    std::process::ExitCode::FAILURE
}
