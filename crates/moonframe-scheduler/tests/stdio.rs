//! Process-level coverage uses only the Python standard library.
#[cfg(unix)]
#[test]
fn real_clients_and_daemon_restart() -> std::io::Result<()> {
    // Read as it runs, not with `env!`: a `RUSTC_WRAPPER` that is a script for
    // dash, as on a CI runner, loses variables with a hyphen in their name.
    let daemon =
        std::env::var("CARGO_BIN_EXE_moonframe-schedulerd").map_err(std::io::Error::other)?;
    let status = std::process::Command::new("python3")
        .args(["-B", "smoke.py", &daemon])
        .status()?;
    assert!(status.success());
    Ok(())
}
