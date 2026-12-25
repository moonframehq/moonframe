//! Process-level coverage uses only the Python standard library.
#[cfg(unix)]
#[test]
fn real_clients_and_daemon_restart() -> std::io::Result<()> {
    // Cargo names the daemon when it builds it for a test run; a check of
    // every target that builds no binary (clippy in CI) may leave it out.
    let Some(daemon) = option_env!("CARGO_BIN_EXE_moonframe-schedulerd") else {
        return Ok(());
    };
    let status = std::process::Command::new("python3")
        .args(["-B", "smoke.py", daemon])
        .status()?;
    assert!(status.success());
    Ok(())
}
