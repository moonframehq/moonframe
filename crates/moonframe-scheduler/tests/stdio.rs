//! Process-level coverage uses only the Python standard library.
#[cfg(unix)]
#[test]
fn real_clients_and_daemon_restart() -> std::io::Result<()> {
    let status = std::process::Command::new("python3")
        .args(["-B", "smoke.py", env!("CARGO_BIN_EXE_moonframe-schedulerd")])
        .status()?;
    assert!(status.success());
    Ok(())
}
