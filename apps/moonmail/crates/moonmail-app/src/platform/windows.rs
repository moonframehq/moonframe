use {
    anyhow::{Context, Result},
    moonmail_network::SecretString,
    std::{
        fs::File,
        io::Write,
        path::PathBuf,
        process::{Command, Stdio},
    },
};

const FALLBACK_FONTS: &[&str] = &[
    "Arial",
    "Cascadia Mono",
    "Consolas",
    "JetBrains Mono",
    "Segoe UI",
];

pub(super) fn installed_fonts() -> Vec<String> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let families: Vec<String> = db
        .faces()
        .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
        .collect();
    if families.is_empty() {
        FALLBACK_FONTS.iter().map(|&name| name.to_owned()).collect()
    } else {
        families
    }
}

pub(super) fn preview_attachment(
    directory: tempfile::TempDir,
    path: PathBuf,
    media_type: &str,
) -> Result<Option<tempfile::TempDir>> {
    super::ensure_safe_external_preview(&path, media_type, None)?;
    open::that_detached(&path).context("Could not open attachment with the default viewer")?;
    Ok(Some(directory))
}

pub(super) fn copy_to_clipboard(text: &str) -> Result<()> {
    let mut child = Command::new("clip")
        .stdin(Stdio::piped())
        .spawn()
        .context("Could not start clip")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(&super::encode_windows_clip_utf16le(text))?;
    }
    let status = child.wait()?;
    anyhow::ensure!(status.success(), "clip failed");
    Ok(())
}

pub(super) fn prompt_password(email: &str) -> Result<SecretString> {
    anyhow::bail!("Enter the app password from a terminal with `moonmail password {email}`")
}

pub(super) fn session_name() -> String {
    std::env::var("SESSIONNAME")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "windows".to_owned())
}

pub(super) fn lookup_mx(domain: &str) -> Option<String> {
    let output = Command::new("nslookup")
        .args(["-type=MX", "-timeout=2", domain])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let parsed = super::parse_windows_nslookup_mx(&String::from_utf8_lossy(&output.stdout));
    (!parsed.is_empty()).then_some(parsed)
}

pub(super) fn run_spamsieve_script(
    _input: File,
    _script: &str,
    _operation: &str,
) -> Result<Vec<u8>> {
    anyhow::bail!("SpamSieve requires macOS")
}
