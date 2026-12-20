use {
    anyhow::{Context, Result},
    moonmail_network::{ExposeSecret, SecretString},
    std::{
        fs::File,
        io::Write,
        path::PathBuf,
        process::{Command, Stdio},
    },
};

pub(super) fn installed_fonts() -> Vec<String> {
    core_text::font_collection::get_family_names()
        .iter()
        .map(|name| name.to_string())
        .collect()
}

pub(super) fn preview_attachment(
    directory: tempfile::TempDir,
    path: PathBuf,
    _media_type: &str,
) -> Result<Option<tempfile::TempDir>> {
    let mut preview = Command::new("/usr/bin/qlmanage")
        .arg("-p")
        .arg(path)
        .spawn()
        .context("Could not open Quick Look")?;
    std::thread::spawn(move || {
        let _ = preview.wait();
        drop(directory);
    });
    Ok(None)
}

pub(super) fn copy_to_clipboard(text: &str) -> Result<()> {
    let mut child = Command::new("pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .context("Could not start pbcopy")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }
    let status = child.wait()?;
    anyhow::ensure!(status.success(), "pbcopy failed");
    Ok(())
}

pub(super) fn prompt_password(email: &str) -> Result<SecretString> {
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", "on run argv\nset answer to display dialog (\"Enter the account credential for \" & item 1 of argv) with title \"Connect to Moonmail\" default answer \"\" with hidden answer buttons {\"Cancel\", \"Connect\"} default button \"Connect\" cancel button \"Cancel\"\nreturn text returned of answer\nend run", email])
        .output()?;
    anyhow::ensure!(output.status.success(), "Account connection cancelled");
    let password = SecretString::from(
        String::from_utf8(output.stdout)
            .map_err(|_| anyhow::anyhow!("Invalid credential encoding"))?,
    );
    let entered = password.expose_secret().trim_end_matches('\n');
    anyhow::ensure!(!entered.is_empty(), "Enter an app password");
    Ok(entered.into())
}

pub(super) fn session_name() -> String {
    Command::new("/bin/launchctl")
        .arg("managername")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned())
}

pub(super) fn lookup_mx(domain: &str) -> Option<String> {
    let output = Command::new("/usr/bin/dig")
        .args(["+short", "+time=2", "+tries=1", "MX", domain])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(super) fn run_spamsieve_script(input: File, script: &str, operation: &str) -> Result<Vec<u8>> {
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", script, operation])
        .stdin(input)
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "Could not run the SpamSieve script"
    );
    Ok(output.stdout)
}
